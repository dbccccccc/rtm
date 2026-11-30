//! Network adapters: throughput from `GetIfTable2`, addresses from `GetAdaptersAddresses`.

use super::util::{from_wide_buf, from_wide_ptr};
use crate::model::{NetInfo, push_hist};
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Instant;
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GetAdaptersAddresses, GetIfTable2, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;

const IF_TYPE_ETHERNET: u32 = 6;
const IF_TYPE_PPP: u32 = 23;
const IF_TYPE_LOOPBACK: u32 = 24;
const IF_TYPE_IEEE80211: u32 = 71;
const IF_TYPE_TUNNEL: u32 = 131;
const IF_TYPE_WWANPP: u32 = 243;
const IF_TYPE_WWANPP2: u32 = 244;

const AF_INET: u16 = 2;
const AF_INET6: u16 = 23;

#[derive(Default, Clone)]
struct Addrs {
    ipv4: Vec<String>,
    ipv6: Vec<String>,
    dns_suffix: String,
}

#[derive(Default)]
struct Hist {
    send: Vec<f32>,
    recv: Vec<f32>,
    seen: bool,
}

pub struct NetSampler {
    prev: HashMap<u64, (u64, u64)>,
    prev_time: Option<Instant>,
    hist: HashMap<u64, Hist>,
    addrs: HashMap<u64, Addrs>,
    addrs_time: Option<Instant>,
}

impl NetSampler {
    pub fn new() -> Self {
        Self {
            prev: HashMap::new(),
            prev_time: None,
            hist: HashMap::new(),
            addrs: HashMap::new(),
            addrs_time: None,
        }
    }

    pub fn sample(&mut self) -> Vec<NetInfo> {
        let now = Instant::now();
        let elapsed = self
            .prev_time
            .map(|t| now.duration_since(t).as_secs_f64())
            .unwrap_or(0.0);
        self.prev_time = Some(now);

        if self
            .addrs_time
            .map(|t| t.elapsed().as_secs() >= 5)
            .unwrap_or(true)
        {
            self.addrs = query_addresses();
            self.addrs_time = Some(now);
        }

        let mut out: Vec<NetInfo> = Vec::new();
        let mut new_prev = HashMap::new();
        for h in self.hist.values_mut() {
            h.seen = false;
        }

        unsafe {
            let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut table).0 != 0 || table.is_null() {
                return out;
            }
            let count = (*table).NumEntries as usize;
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), count);
            for row in rows {
                if !wanted(row) {
                    continue;
                }
                let key = row.InterfaceLuid.Value;
                let (mut send_bps, mut recv_bps) = (0f64, 0f64);
                if let Some((ps, pr)) = self.prev.get(&key)
                    && elapsed > 0.0
                {
                    send_bps = row.OutOctets.saturating_sub(*ps) as f64 * 8.0 / elapsed;
                    recv_bps = row.InOctets.saturating_sub(*pr) as f64 * 8.0 / elapsed;
                }
                new_prev.insert(key, (row.OutOctets, row.InOctets));

                let hist = self.hist.entry(key).or_default();
                hist.seen = true;
                push_hist(&mut hist.send, send_bps as f32);
                push_hist(&mut hist.recv, recv_bps as f32);

                let addrs = self.addrs.get(&key).cloned().unwrap_or_default();
                let kind = match row.Type {
                    IF_TYPE_IEEE80211 => "Wi-Fi",
                    IF_TYPE_ETHERNET => "Ethernet",
                    IF_TYPE_PPP => "PPP",
                    IF_TYPE_WWANPP | IF_TYPE_WWANPP2 => "Cellular",
                    _ => "Network",
                };
                out.push(NetInfo {
                    key,
                    alias: from_wide_buf(&row.Alias),
                    adapter: from_wide_buf(&row.Description),
                    kind: kind.to_string(),
                    ipv4: addrs.ipv4,
                    ipv6: addrs.ipv6,
                    dns_suffix: addrs.dns_suffix,
                    link_bps: row.ReceiveLinkSpeed.max(row.TransmitLinkSpeed),
                    send_bps,
                    recv_bps,
                    total_sent: row.OutOctets,
                    total_recv: row.InOctets,
                    hist_send: hist.send.clone(),
                    hist_recv: hist.recv.clone(),
                });
            }
            FreeMibTable(table as *const _);
        }

        self.prev = new_prev;
        self.hist.retain(|_, h| h.seen);
        // Physical adapters first, then by name.
        out.sort_by(|a, b| {
            let rank = |n: &NetInfo| match n.kind.as_str() {
                "Ethernet" => 0,
                "Wi-Fi" => 1,
                _ => 2,
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.alias.to_lowercase().cmp(&b.alias.to_lowercase()))
        });
        out
    }
}

/// Connected, non-filter, non-loopback interfaces - roughly what Task Manager lists.
fn wanted(row: &MIB_IF_ROW2) -> bool {
    if row.OperStatus != IfOperStatusUp {
        return false;
    }
    if row.Type == IF_TYPE_LOOPBACK || row.Type == IF_TYPE_TUNNEL {
        return false;
    }
    // bit 1 = FilterInterface (lightweight filter / QoS layers that duplicate the real adapter)
    let flags = row.InterfaceAndOperStatusFlags._bitfield;
    if flags & 0b10 != 0 {
        return false;
    }
    // Hide the remaining per-layer duplicates that Windows names "<adapter>-<filter>-0000".
    let desc = from_wide_buf(&row.Description);
    if desc.ends_with("-0000") {
        return false;
    }
    true
}

fn query_addresses() -> HashMap<u64, Addrs> {
    let mut map = HashMap::new();
    unsafe {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut size = 32 * 1024u32;
        let mut buf: Vec<u64> = Vec::new();
        let mut ok = false;
        for _ in 0..4 {
            buf = vec![0u64; (size as usize).div_ceil(8)];
            let rc = GetAdaptersAddresses(
                0,
                flags,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut size,
            );
            if rc == 0 {
                ok = true;
                break;
            }
            if rc != 111 {
                // anything but ERROR_BUFFER_OVERFLOW
                break;
            }
        }
        if !ok {
            return map;
        }
        let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        let mut guard = 0;
        while !p.is_null() && guard < 512 {
            guard += 1;
            let a = &*p;
            let mut addrs = Addrs {
                dns_suffix: from_wide_ptr(a.DnsSuffix.0),
                ..Default::default()
            };
            let mut u = a.FirstUnicastAddress;
            let mut guard2 = 0;
            while !u.is_null() && guard2 < 64 {
                guard2 += 1;
                let ua = &*u;
                let sa = ua.Address.lpSockaddr as *const u8;
                let len = ua.Address.iSockaddrLength as usize;
                if !sa.is_null() && len >= 8 {
                    let bytes = std::slice::from_raw_parts(sa, len);
                    let family = u16::from_le_bytes([bytes[0], bytes[1]]);
                    if family == AF_INET {
                        addrs.ipv4.push(
                            Ipv4Addr::new(bytes[4], bytes[5], bytes[6], bytes[7]).to_string(),
                        );
                    } else if family == AF_INET6 && len >= 28 {
                        let mut raw = [0u8; 16];
                        raw.copy_from_slice(&bytes[8..24]);
                        let ip = Ipv6Addr::from(raw);
                        let scope =
                            u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
                        if scope != 0 && (raw[0] == 0xfe && raw[1] & 0xc0 == 0x80) {
                            addrs.ipv6.push(format!("{ip}%{scope}"));
                        } else {
                            addrs.ipv6.push(ip.to_string());
                        }
                    }
                }
                u = ua.Next;
            }
            map.insert(a.Luid.Value, addrs);
            p = a.Next;
        }
    }
    map
}
