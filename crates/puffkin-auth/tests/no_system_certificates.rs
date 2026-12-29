//! Alone in its file, because it changes the environment of its process.
#![cfg(target_os = "linux")]

/// Like in a small container without the package `ca-certificates`.
#[test]
fn builds_a_client_without_system_certificates() {
    for name in ["SSL_CERT_FILE", "SSL_CERT_DIR"] {
        // SAFETY: no other thread of this process uses the environment.
        unsafe { std::env::set_var(name, "/dev/null") };
    }
    let client = puffkin_auth::build_client(|builder| builder);
    assert!(client.is_ok(), "{client:?}");
}
