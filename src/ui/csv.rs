//! RFC-4180 CSV builder with UTF-8 BOM and spreadsheet formula-injection protection.

use std::borrow::Cow;

/// Neutralize spreadsheet formula prefixes (`=`, `+`, `-`, `@`, or leading `\t`/`\r`/`\n`) so
/// external process names / command lines cannot execute formulas when opened in Excel.
fn neutralize_formula(cell: &str) -> Cow<'_, str> {
    if cell.starts_with(['\t', '\r', '\n']) || cell.trim_start().starts_with(['=', '+', '-', '@']) {
        let mut guarded = String::with_capacity(cell.len() + 1);
        guarded.push('\'');
        guarded.push_str(cell);
        Cow::Owned(guarded)
    } else {
        Cow::Borrowed(cell)
    }
}

fn push_field(out: &mut String, value: &str) {
    if value.contains([',', '"', '\r', '\n']) {
        out.push('"');
        for ch in value.chars() {
            if ch == '"' {
                out.push('"');
            }
            out.push(ch);
        }
        out.push('"');
    } else {
        out.push_str(value);
    }
}

/// Build an Excel-safe UTF-8 CSV document (`\u{FEFF}` BOM, `\r\n` line endings, RFC-4180 quoting).
pub fn build_csv(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut out = String::with_capacity(64 + rows.len() * headers.len().max(1) * 16);
    out.push('\u{FEFF}');
    for (i, header) in headers.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let safe = neutralize_formula(header);
        push_field(&mut out, &safe);
    }
    out.push_str("\r\n");

    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let safe = neutralize_formula(cell);
            push_field(&mut out, &safe);
        }
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::build_csv;

    #[test]
    fn emits_utf8_bom_crlf_and_handles_empty_rows() {
        let csv = build_csv(&["Name", "CPU", "Memory"], &[]);
        assert!(csv.starts_with('\u{FEFF}'));
        assert_eq!(csv, "\u{FEFF}Name,CPU,Memory\r\n");
    }

    #[test]
    fn quotes_commas_quotes_and_newlines_per_rfc4180() {
        let rows = vec![vec![
            "a,\"b\"\r\nc".to_string(),
            "plain".to_string(),
            "中文,值".to_string(),
        ]];
        let csv = build_csv(&["Command", "Name", "Note"], &rows);
        assert_eq!(
            csv,
            "\u{FEFF}Command,Name,Note\r\n\"a,\"\"b\"\"\r\nc\",plain,\"中文,值\"\r\n"
        );
    }

    #[test]
    fn neutralizes_excel_formula_injection() {
        let rows = vec![vec![
            "=CMD|' /C calc'!A0".to_string(),
            "+1+1".to_string(),
            "-2+3".to_string(),
            "@SUM(1,2)".to_string(),
            "\t=1+1".to_string(),
            " @test".to_string(),
            "\n=evil".to_string(),
            "–".to_string(), // en-dash is not ASCII '-', must remain untouched
        ]];
        let csv = build_csv(&["A", "B", "C", "D", "E", "F", "G", "H"], &rows);
        assert_eq!(
            csv,
            "\u{FEFF}A,B,C,D,E,F,G,H\r\n'=CMD|' /C calc'!A0,'+1+1,'-2+3,\"'@SUM(1,2)\",'\t=1+1,' @test,\"'\n=evil\",–\r\n"
        );
    }
}
