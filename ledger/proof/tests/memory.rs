//! Runs itself again under a cap that is too small, to see that the cap holds.

#![allow(clippy::unwrap_used)]

use std::process::Command;
use weave_proof::memory::{VARIABLE, limit};

const CHILD: &str = "WEAVE_MEMORY_TEST_CHILD";

#[test]
fn going_over_the_cap_ends_only_the_prover() {
    if std::env::var_os(CHILD).is_some() {
        limit().unwrap();
        let big = vec![1u8; 200 << 20];
        println!("allocated {}", std::hint::black_box(big).len());
        return;
    }
    let child = |mb: &str| {
        let me = std::env::current_exe().unwrap();
        Command::new(me)
            .arg("--nocapture")
            .env(CHILD, "1")
            .env(VARIABLE, mb)
            .status()
            .unwrap()
    };
    assert!(child("400").success());
    if cfg!(target_os = "linux") {
        assert!(!child("100").success());
    }
}
