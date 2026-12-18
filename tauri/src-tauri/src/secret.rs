use rand::rngs::OsRng;
use rand::RngCore;
use std::fs;
use std::path::Path;
use tauri::{AppHandle, Manager};

const SECRET_FILE_NAME: &str = "jwt_secret";
const SECRET_HEX_LEN: usize = 64; // 32 random bytes, hex-encoded

/// Each desktop install signs its own login tokens (and the Square OAuth
/// `state`, which shares the same secret via app/core/jwt_secret.py) with a
/// random value generated once and persisted here, instead of the public
/// dev-only default the app would otherwise fall back to (SEC-3, #369).
///
/// Reuses the existing value across restarts/upgrades so sessions survive
/// them. A missing, empty, or malformed file (first run, or a corrupted
/// install) is treated the same way: generate a fresh one. That invalidates
/// any existing logins, which is acceptable -- same as a brand-new install --
/// and is logged so it's visible rather than silent.
pub fn load_or_create_jwt_secret(handle: &AppHandle) -> Result<String, String> {
    let dir = handle
        .path()
        .app_data_dir()
        .map_err(|err| format!("could not resolve the app data directory: {err}"))?;
    fs::create_dir_all(&dir)
        .map_err(|err| format!("could not create {}: {err}", dir.display()))?;

    let path = dir.join(SECRET_FILE_NAME);
    if let Some(existing) = read_valid_secret(&path) {
        return Ok(existing);
    }

    let fresh = generate_secret();
    write_secret(&path, &fresh)?;
    log::info!("generated a new per-install JWT secret at {}", path.display());
    Ok(fresh)
}

fn read_valid_secret(path: &Path) -> Option<String> {
    let contents = fs::read_to_string(path).ok()?;
    let trimmed = contents.trim();
    if is_valid_secret(trimmed) {
        Some(trimmed.to_string())
    } else {
        if !trimmed.is_empty() {
            log::warn!(
                "existing JWT secret file at {} is malformed; regenerating (existing logins will \
                 need to sign in again)",
                path.display()
            );
        }
        None
    }
}

fn is_valid_secret(value: &str) -> bool {
    value.len() == SECRET_HEX_LEN && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn generate_secret() -> String {
    let mut bytes = [0u8; SECRET_HEX_LEN / 2];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn write_secret(path: &Path, secret: &str) -> Result<(), String> {
    fs::write(path, secret).map_err(|err| format!("could not write {}: {err}", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o600);
        fs::set_permissions(path, perms)
            .map_err(|err| format!("could not set permissions on {}: {err}", path.display()))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ims-secret-test-{name}-{}-{}",
            std::process::id(),
            fastrand_seed()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    // No extra dependency just for a one-off unique suffix in tests.
    fn fastrand_seed() -> u64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().subsec_nanos() as u64
    }

    #[test]
    fn generates_a_valid_secret_in_a_fresh_dir() {
        let dir = temp_dir("fresh");
        let path = dir.join(SECRET_FILE_NAME);
        let fresh = generate_secret();
        write_secret(&path, &fresh).unwrap();

        assert!(is_valid_secret(&fresh));
        assert_eq!(read_valid_secret(&path).as_deref(), Some(fresh.as_str()));

        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn reuses_the_persisted_secret() {
        let dir = temp_dir("reuse");
        let path = dir.join(SECRET_FILE_NAME);
        let first = generate_secret();
        write_secret(&path, &first).unwrap();

        let reloaded = read_valid_secret(&path);
        assert_eq!(reloaded.as_deref(), Some(first.as_str()));

        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn corrupted_file_is_rejected_so_a_fresh_secret_is_generated() {
        let dir = temp_dir("corrupt");
        let path = dir.join(SECRET_FILE_NAME);
        fs::write(&path, "not-a-valid-secret").unwrap();

        assert_eq!(read_valid_secret(&path), None);

        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn empty_file_is_rejected_so_a_fresh_secret_is_generated() {
        let dir = temp_dir("empty");
        let path = dir.join(SECRET_FILE_NAME);
        fs::write(&path, "").unwrap();

        assert_eq!(read_valid_secret(&path), None);

        fs::remove_dir_all(dir).ok();
    }
}
