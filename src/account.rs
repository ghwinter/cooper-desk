//! User-selected API keys and the current user's optional encrypted account list.
use std::{
    collections::HashSet,
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr, slice, str,
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Credentials::{
            CRED_MAX_GENERIC_TARGET_NAME_LENGTH, CRED_TYPE_GENERIC, CREDENTIALW, CredFree,
            CredReadW,
        },
        Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    },
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_TYPE_DISK, GetDriveTypeW, GetFileType, MOVEFILE_REPLACE_EXISTING,
        MOVEFILE_WRITE_THROUGH, MoveFileExW,
    },
};
use zeroize::{Zeroize, Zeroizing};

pub type Secret = Zeroizing<String>;
type Buffer = Zeroizing<Vec<u8>>;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CliAccess {
    #[default]
    Off,
    Read,
    Draft,
    Manage,
    Send,
}

#[derive(Clone)]
pub struct Account {
    pub address: String,
    pub id: String,
    pub key: Secret,
    pub cli: CliAccess,
}

const MAX_IMPORT: usize = 64 * 1024;
const MAX_VAULT: usize = 4 * 1024 * 1024;
const INVALID_KEY: &str = "密钥格式无效，请提供单行 Cooper API 密钥。";
const INVALID_FILE: &str =
    "请选择本机上的普通小文件，内容应为单行密钥、JSON 或当前用户的 DPAPI 数据。";
const INVALID_LIST: &str = "账户列表格式无效，或存在重复的邮箱地址或编号。";
const STORE_ERROR: &str = "无法访问本机账户存储，请检查 Windows 用户目录和权限。";
const CONFLICT: &str = "其他窗口正在保存或已更新账户，请重新打开程序后再试。";

pub fn valid_id(id: &str) -> bool {
    id.strip_prefix("inb_").is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    })
}

// Cooper returns bare mailbox addresses, never display names or header lists.
pub fn valid_address(address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    address.len() <= 254
        && local.len() <= 64
        && local.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_\x60{|}~".contains(&c))
        })
        && domain.contains('.')
        && domain.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

fn clean(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('\u{feff}').unwrap_or(text).trim()
}

fn valid_token(key: &str) -> bool {
    let token = key.trim_end_matches('=');
    // Keep unrelated passwords and tokens out of Cooper requests.
    let Some(suffix) = token
        .strip_prefix("coop_")
        .and_then(|s| s.strip_prefix("live_").or_else(|| s.strip_prefix("at_")))
    else {
        return false;
    };
    !suffix.is_empty()
        && key.len() <= 4096
        && token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-._~+/".contains(&c))
}

pub fn parse_key(text: &str) -> Result<Secret, String> {
    let mut key = clean(text);
    if key
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("Bearer "))
    {
        key = key[7..].trim_start_matches(' ');
    }
    if !valid_token(key) {
        return Err(INVALID_KEY.into());
    }
    Ok(Zeroizing::new(key.to_owned()))
}

fn import(bytes: &[u8]) -> Result<Secret, String> {
    #[derive(Deserialize)]
    struct Input<'a> {
        #[serde(alias = "api_key")]
        key: &'a str,
    }
    let text = clean(str::from_utf8(bytes).map_err(|_| INVALID_FILE)?);
    if text.starts_with('{') {
        let input: Input<'_> = serde_json::from_str(text).map_err(|_| INVALID_FILE)?;
        parse_key(input.key)
    } else {
        parse_key(text)
    }
}

// Reject UNC/device paths, mapped network drives, alternate streams and junctions
// before opening the file. Never search for credentials or follow a final symlink.
pub(crate) fn check_local(path: &Path) -> Result<(), String> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err(INVALID_FILE.into());
    };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
        return Err(INVALID_FILE.into());
    };
    if parts.next() != Some(Component::RootDir)
        || !parts.all(
            |part| matches!(part, Component::Normal(n) if !n.as_encoded_bytes().contains(&b':')),
        )
    {
        return Err(INVALID_FILE.into());
    }
    let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: root is a NUL-terminated drive root. Allow removable, fixed and RAM disks.
    if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6) {
        return Err(INVALID_FILE.into());
    }
    let mut current = PathBuf::new();
    for part in path.parent().ok_or(INVALID_FILE)?.components() {
        current.push(part);
        if !matches!(part, Component::Normal(_)) {
            continue;
        }
        match fs::symlink_metadata(&current) {
            Ok(m) if m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            _ => return Err(INVALID_FILE.into()),
        }
    }
    Ok(())
}

pub(crate) fn read_file(path: &Path, limit: usize) -> Result<Option<Buffer>, String> {
    check_local(path)?;
    let mut file = match File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(INVALID_FILE.into()),
    };
    let m = file.metadata().map_err(|_| INVALID_FILE)?;
    // SAFETY: file owns this handle until after GetFileType returns.
    if !m.is_file()
        || m.len() == 0
        || m.len() > limit as u64
        || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || unsafe { GetFileType(file.as_raw_handle()) } != FILE_TYPE_DISK
    {
        return Err(INVALID_FILE.into());
    }
    let mut bytes = Zeroizing::new(vec![0; m.len() as usize]);
    file.read_exact(&mut bytes).map_err(|_| INVALID_FILE)?;
    Ok(Some(bytes))
}

pub fn from_file(path: &Path) -> Result<Secret, String> {
    let mut bytes = read_file(path, MAX_IMPORT)?.ok_or("未找到所选的密钥文件。")?;
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("dpapi"))
    {
        import(dpapi(&mut bytes, false)?.bytes())
    } else {
        import(&bytes)
    }
}

fn decode_password(bytes: &[u8]) -> Result<Secret, String> {
    // Generic credentials created by Windows use UTF-16LE. Programs may write UTF-8.
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.get(1) == Some(&0) {
        if !bytes.len().is_multiple_of(2) {
            return Err(INVALID_KEY.into());
        }
        let units = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
        let mut text = Zeroizing::new(String::with_capacity(bytes.len() * 2));
        for c in char::decode_utf16(units) {
            text.push(c.map_err(|_| INVALID_KEY)?);
        }
        parse_key(text.strip_suffix('\0').unwrap_or(&text))
    } else {
        let text = str::from_utf8(bytes).map_err(|_| INVALID_KEY)?;
        parse_key(text.strip_suffix('\0').unwrap_or(text))
    }
}

pub fn from_credential(target: &str) -> Result<Secret, String> {
    if target.trim().is_empty()
        || target.chars().any(char::is_control)
        || target.encode_utf16().count() > CRED_MAX_GENERIC_TARGET_NAME_LENGTH as usize
    {
        return Err("请输入 Windows 通用凭据的完整目标名称。".into());
    }
    let name: Vec<u16> = target.encode_utf16().chain([0]).collect();
    let mut raw: *mut CREDENTIALW = ptr::null_mut();
    // SAFETY: name is NUL-terminated, raw is an out parameter. Only the entered
    // target is requested, with the generic type and no wildcard or enumeration.
    if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) } == 0 || raw.is_null() {
        return Err("无法读取指定的 Windows 通用凭据，请检查目标名称。".into());
    }
    // SAFETY: CredReadW allocated this credential and its blob together. Access
    // them only until CredFree, clearing the password on success and failure.
    unsafe {
        let c = &*raw;
        let result = if c.CredentialBlob.is_null() || c.CredentialBlobSize == 0 {
            Err(INVALID_KEY.into())
        } else {
            let bytes = slice::from_raw_parts_mut(c.CredentialBlob, c.CredentialBlobSize as usize);
            let result = decode_password(bytes);
            bytes.zeroize();
            result
        };
        CredFree(raw.cast());
        result
    }
}

pub(crate) struct Blob(CRYPT_INTEGER_BLOB);

impl Blob {
    pub(crate) fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: Blob owns a non-null allocation returned by DPAPI.
        unsafe { slice::from_raw_parts_mut(self.0.pbData, self.0.cbData as usize) }
    }
}

impl Drop for Blob {
    fn drop(&mut self) {
        self.bytes().zeroize();
        // SAFETY: This is the only owner, and DPAPI specifies LocalFree.
        unsafe { LocalFree(self.0.pbData.cast()) };
    }
}

pub(crate) fn dpapi(bytes: &mut [u8], protect: bool) -> Result<Blob, String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().map_err(|_| INVALID_LIST)?,
        pbData: bytes.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: Both blobs and bytes remain live for the call. No machine scope,
    // optional entropy, prompt or description. The user profile supplies the key.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return Err(if protect {
            "Windows 无法加密账户，原记录未更改。"
        } else {
            "无法解密，请确认文件完整且属于当前 Windows 用户。"
        }
        .into());
    }
    Ok(Blob(out))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry<'a> {
    address: &'a str,
    id: &'a str,
    key: &'a str,
    #[serde(default)]
    cli: CliAccess,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Vault<'a> {
    version: u8,
    #[serde(borrow)]
    accounts: Vec<Entry<'a>>,
}

impl Vault<'_> {
    fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        let mut addresses = HashSet::new();
        if self.version != 1
            || self.accounts.is_empty()
            || self.accounts.iter().any(|a| {
                !valid_id(a.id)
                    || !valid_address(a.address)
                    || !valid_token(a.key)
                    || !ids.insert(a.id)
                    || !addresses.insert(a.address.to_ascii_lowercase())
            })
        {
            return Err(INVALID_LIST.into());
        }
        Ok(())
    }
}

fn encode(accounts: &[Account]) -> Result<Buffer, String> {
    let vault = Vault {
        version: 1,
        accounts: accounts
            .iter()
            .map(|a| Entry {
                address: &a.address,
                id: &a.id,
                key: &a.key,
                cli: a.cli,
            })
            .collect(),
    };
    vault.validate()?;
    // None of the validated fields need JSON escapes. Reserve a strict upper
    // bound before writing so reallocations never abandon private data.
    let cap = 64
        + accounts
            .iter()
            .map(|a| 64 + a.address.len() + a.id.len() + a.key.len())
            .sum::<usize>();
    if cap > MAX_VAULT {
        return Err("账户列表过大，未保存。".into());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(cap));
    serde_json::to_writer(&mut *bytes, &vault).map_err(|_| INVALID_LIST)?;
    Ok(bytes)
}

fn decode(bytes: &[u8]) -> Result<Vec<Account>, String> {
    let vault: Vault<'_> = serde_json::from_slice(bytes).map_err(|_| INVALID_LIST)?;
    vault.validate()?;
    Ok(vault
        .accounts
        .into_iter()
        .map(|a| Account {
            address: a.address.to_owned(),
            id: a.id.to_owned(),
            key: Zeroizing::new(a.key.to_owned()),
            cli: a.cli,
        })
        .collect())
}

pub(crate) fn vault_path() -> Result<PathBuf, String> {
    let base = env::var_os("LOCALAPPDATA").ok_or(STORE_ERROR)?;
    let path = PathBuf::from(base)
        .join("CooperDesk")
        .join("accounts.dpapi");
    check_local(&path).map_err(|_| STORE_ERROR)?;
    Ok(path)
}

// Keep only the previous ciphertext for optimistic concurrency control. A
// missing snapshot never permits replacing a pre-existing file.
static SNAPSHOT: Mutex<Option<Buffer>> = Mutex::new(None);

pub fn load_saved() -> Result<Vec<Account>, String> {
    load_at(&vault_path()?)
}

fn load_at(path: &Path) -> Result<Vec<Account>, String> {
    let mut previous = SNAPSHOT.lock().map_err(|_| STORE_ERROR)?;
    let mut current = read_file(path, MAX_VAULT).map_err(|_| STORE_ERROR)?;
    let accounts = match current.as_mut() {
        Some(encrypted) => decode(dpapi(encrypted, false)?.bytes())?,
        None => vec![],
    };
    *previous = current;
    Ok(accounts)
}

pub(crate) fn replace_file(path: &Path, ciphertext: &[u8]) -> Result<(), String> {
    // Never put plaintext on disk. Same-directory rename preserves the old
    // vault until every byte of the new vault has been written and flushed.
    let tmp = path.with_file_name(format!("accounts-{}.tmp", Uuid::new_v4()));
    let mut out = File::create_new(&tmp).map_err(|_| STORE_ERROR)?;
    let written = out.write_all(ciphertext).and_then(|_| out.sync_all());
    drop(out);
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let src = wide(&tmp);
    let dest = wide(path);
    // SAFETY: The two paths are distinct, NUL-terminated and live through the call.
    if written.is_err()
        || unsafe {
            MoveFileExW(
                src.as_ptr(),
                dest.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
    {
        let _ = fs::remove_file(&tmp);
        return Err(STORE_ERROR.into());
    }
    Ok(())
}

pub fn save(accounts: &[Account]) -> Result<(), String> {
    save_at(vault_path()?, accounts)
}

fn save_at(path: PathBuf, accounts: &[Account]) -> Result<(), String> {
    let mut previous = SNAPSHOT.lock().map_err(|_| STORE_ERROR)?;
    check_local(&path).map_err(|_| STORE_ERROR)?;
    let dir = path.parent().ok_or(STORE_ERROR)?;
    if accounts.is_empty() && previous.is_none() && !dir.try_exists().map_err(|_| STORE_ERROR)? {
        return Ok(());
    }
    fs::create_dir_all(dir).map_err(|_| STORE_ERROR)?;
    // A short-lived exclusive lock serializes the compare-and-replace across
    // application instances. Windows removes it even if the process exits.
    let _guard = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(dir.join("accounts.lock"))
        .map_err(|_| CONFLICT)?;
    let current = read_file(&path, MAX_VAULT).map_err(|_| STORE_ERROR)?;
    if *previous != current {
        return Err(CONFLICT.into());
    }
    if accounts.is_empty() {
        if current.is_some() {
            fs::remove_file(&path).map_err(|_| STORE_ERROR)?;
        }
        *previous = None;
    } else {
        let mut plaintext = encode(accounts)?;
        let mut encrypted = dpapi(&mut plaintext, true)?;
        drop(plaintext);
        let bytes = encrypted.bytes();
        if bytes.is_empty() || bytes.len() > MAX_VAULT {
            return Err(INVALID_LIST.into());
        }
        replace_file(&path, bytes)?;
        *previous = Some(Zeroizing::new(bytes.to_vec()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generated(kind: &str) -> String {
        format!("coop_{kind}_{}", Uuid::new_v4().simple())
    }

    fn mailbox() -> Account {
        Account {
            id: format!("inb_{}", Uuid::new_v4().simple()),
            address: format!("{}@example.invalid", Uuid::new_v4().simple()),
            key: Zeroizing::new(generated("live")),
            cli: CliAccess::Off,
        }
    }

    #[test]
    fn legacy_accounts_deny_cli_until_explicitly_enabled() {
        let mut a = mailbox();
        let legacy = serde_json::json!({
            "version": 1,
            "accounts": [{"id": a.id, "address": a.address, "key": a.key.as_str()}]
        });
        let old = decode(&serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(old[0].cli, CliAccess::Off);
        for cli in [
            CliAccess::Off,
            CliAccess::Read,
            CliAccess::Draft,
            CliAccess::Manage,
            CliAccess::Send,
        ] {
            a.cli = cli;
            let data = encode(std::slice::from_ref(&a)).unwrap();
            assert_eq!(decode(&data).unwrap()[0].cli, cli);
        }
    }

    #[test]
    fn accepts_bom_whitespace_and_authorization_values() {
        for kind in ["live", "at"] {
            let key = generated(kind);
            let text = format!("\u{feff} Bearer {key}\r\n");
            assert_eq!(parse_key(&text).unwrap().as_str(), key);
            assert_eq!(import(text.as_bytes()).unwrap().as_str(), key);
        }
    }

    #[test]
    fn rejects_foreign_malformed_and_multiline_secrets() {
        let key = generated("live");
        for value in [
            "",
            "=",
            " ",
            &generated("other"),
            &Uuid::new_v4().to_string(),
            &format!("{key}\n{key}"),
            &format!("{key}\r\nHeader: value"),
            &format!("{key}\0"),
            &format!("{key}=x"),
        ] {
            assert_eq!(parse_key(value).err().as_deref(), Some(INVALID_KEY));
            assert!(decode_password(value.as_bytes()).is_err() || value.ends_with('\0'));
        }
    }

    #[test]
    fn accepts_both_json_spellings_ignores_identity_and_rejects_ambiguity() {
        let key = generated("live");
        for field in ["key", "api_key"] {
            let json = serde_json::json!({(field): key, "address": null, "id": null});
            assert_eq!(
                import(&serde_json::to_vec(&json).unwrap())
                    .unwrap()
                    .as_str(),
                key
            );
        }
        let ambiguous = serde_json::json!({"api_key": key, "key": key});
        assert!(import(&serde_json::to_vec(&ambiguous).unwrap()).is_err());
        assert!(import(&[0xff]).is_err());
    }

    #[test]
    fn accepts_generic_password_bytes_in_either_encoding() {
        let key = generated("at");
        assert_eq!(decode_password(key.as_bytes()).unwrap().as_str(), key);
        let wide: Vec<u8> = key
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode_password(&wide).unwrap().as_str(), key);
        assert!(decode_password(&wide[..wide.len() - 1]).is_err());
    }

    #[test]
    fn multiple_inboxes_can_share_one_key_but_not_an_id_or_address() {
        let a = mailbox();
        let mut b = mailbox();
        b.key = a.key.clone();
        let data = encode(&[a.clone(), b.clone()]).unwrap();
        let restored = decode(&data).unwrap();
        assert_eq!(restored.len(), 2);
        assert_eq!(restored[0].address, a.address);
        assert_eq!(restored[1].id, b.id);
        assert!(restored[1].key == a.key);
        assert!(decode(&data[..data.len() - 1]).is_err());
        let mut duplicate = b.clone();
        duplicate.address = a.address.to_ascii_uppercase();
        assert!(encode(&[a.clone(), duplicate]).is_err());
        b.id.clone_from(&a.id);
        assert!(encode(&[a, b]).is_err());
    }

    #[test]
    fn isolated_windows_vault_round_trip_and_manual_import() {
        // Keep fixtures beside the test binary, even with a read-only TEMP.
        let dir = env::current_exe()
            .unwrap()
            .with_file_name(format!("vault-test-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("accounts.dpapi");
        let a = mailbox();
        let b = mailbox();
        assert!(load_at(&path).unwrap().is_empty());
        save_at(path.clone(), &[a.clone(), b.clone()]).unwrap();
        let disk = fs::read(&path).unwrap();
        assert!(
            !disk
                .windows(a.key.len())
                .any(|chunk| chunk == a.key.as_bytes())
        );
        let restored = load_at(&path).unwrap();
        assert_eq!(restored.len(), 2);
        assert!(restored[1].key == b.key);
        save_at(path.clone(), std::slice::from_ref(&a)).unwrap();
        assert_eq!(load_at(&path).unwrap().len(), 1);
        fs::write(&path, disk).unwrap();
        assert_eq!(save_at(path.clone(), &[]).err().as_deref(), Some(CONFLICT));
        assert_eq!(load_at(&path).unwrap().len(), 2);
        save_at(path.clone(), &[]).unwrap();
        assert!(!path.exists());

        let mut data = serde_json::to_vec(&serde_json::json!({"key":a.key.as_str()})).unwrap();
        let mut encrypted = dpapi(&mut data, true).unwrap();
        fs::write(&path, encrypted.bytes()).unwrap();
        assert!(from_file(&path).unwrap() == a.key);
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn rejects_unsafe_paths_and_invalid_metadata_before_io() {
        for tail in [r"server\share\file", r".\pipe\name"] {
            let path = format!(r"\\{tail}");
            assert!(check_local(Path::new(&path)).is_err());
        }
        assert!(check_local(Path::new("relative")).is_err());
        for id in ["", "inb_", "inb_../", "inb_a?b", "inb_a#b", "msg_x"] {
            assert!(!valid_id(id));
        }
        for address in [
            "",
            "@",
            "a..b@example.invalid",
            "a@-b.invalid",
            "a@b.invalid\n",
        ] {
            assert!(!valid_address(address));
        }
    }
}
