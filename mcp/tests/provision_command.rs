//! El binario suelto también pide y corre: sin él, aprovisionar desde un
//! paquete exigiría la app.

#[test]
fn the_standalone_binary_takes_the_provision_command() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_cac-mcp"))
        .args(["provision", "publish"])
        .env_remove("CAC_TOKEN")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(err.contains("cac provision publish --org"), "{err}");
}
