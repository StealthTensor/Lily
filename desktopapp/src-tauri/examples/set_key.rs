//! Throwaway: writes the Groq key into the OS keyring using the exact same
//! service/user pair the app reads, so the attributes match.
fn main() {
    let key = std::env::var("LILY_KEY").expect("LILY_KEY not set");
    let entry = keyring::v1::Entry::new("com.stealthtensor.lily", "groq-api-key")
        .expect("keyring unavailable");
    entry.set_password(key.trim()).expect("store failed");
    let back = entry.get_password().expect("read back failed");
    println!("stored ok, length {}, prefix {}", back.len(), &back[..8.min(back.len())]);
}
