#[test]
fn binary_runs() {
    // smoke: the binary exists and returns a status code
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_runcon"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("runcon (SigmaOS)"));
}
