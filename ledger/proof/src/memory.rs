//! Keeps proving from starving the rest of the machine.

use anyhow::{Context, Result};

/// The largest step so far, a merge at full security, peaks at about 1,700 MB.
pub const DEFAULT_MB: u64 = 3072;
/// Set this to change the limit, in MB.
pub const VARIABLE: &str = "WEAVE_PROVER_MEMORY_MB";

/// Caps the memory this whole process can allocate. Going over ends the process and nothing else.
/// Never raises a lower cap that is already in place. Only Linux enforces it.
pub fn limit() -> Result<()> {
    let mb = match std::env::var(VARIABLE) {
        Ok(text) => text
            .parse()
            .with_context(|| format!("{VARIABLE} is not a number"))?,
        Err(_) => DEFAULT_MB,
    };
    set(mb.saturating_mul(1 << 20))
}

#[cfg(target_os = "linux")]
fn set(bytes: u64) -> Result<()> {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    let now = getrlimit(Resource::Data);
    let current = Some(now.current.map_or(bytes, |old| old.min(bytes)));
    setrlimit(
        Resource::Data,
        Rlimit {
            current,
            maximum: now.maximum,
        },
    )
    .context("limiting memory")
}

#[cfg(not(target_os = "linux"))]
fn set(_bytes: u64) -> Result<()> {
    Ok(())
}
