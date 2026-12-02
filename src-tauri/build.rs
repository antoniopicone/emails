/// The sign-in client IDs built into the app. CI sets them in the environment; for a local
/// build they may also come from an untracked `.env` file at the repository root.
const CLIENT_KEYS: [&str; 3] = ["OPENWREN_GOOGLE_CLIENT_ID", "OPENWREN_GOOGLE_CLIENT_SECRET", "OPENWREN_MICROSOFT_CLIENT_ID"];

fn main() {
    let dotenv = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.env");
    println!("cargo:rerun-if-changed={}", dotenv.display());
    let file = std::fs::read_to_string(&dotenv).unwrap_or_default();
    for key in CLIENT_KEYS {
        println!("cargo:rerun-if-env-changed={key}");
        if std::env::var_os(key).is_some() {
            continue; // the environment wins, and option_env! already sees it
        }
        let value = file.lines().find_map(|line| {
            let (name, value) = line.trim().strip_prefix("export ").unwrap_or(line.trim()).split_once('=')?;
            (name.trim() == key).then(|| value.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
        });
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            println!("cargo:rustc-env={key}={value}");
        }
    }
    tauri_build::build()
}
