//! Windows system access. Everything `unsafe` lives below this module.

pub mod disk;
pub mod etw;
pub mod fileinfo;
pub mod gpu;
pub mod icons;
pub mod net;
pub mod nt;
pub mod pdh;
pub mod perf;
pub mod process;
pub mod reg;
pub mod services;
pub mod shell;
pub mod startup;
pub mod users;
pub mod util;
pub mod windows;
