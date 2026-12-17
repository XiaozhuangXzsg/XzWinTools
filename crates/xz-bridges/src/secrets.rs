use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

#[cfg(windows)]
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
#[cfg(windows)]
use std::{
    collections::BTreeMap,
    ffi::c_void,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{Mutex, OnceLock},
    time::UNIX_EPOCH,
};

#[cfg(windows)]
#[derive(Clone, Eq, PartialEq)]
struct SecretFileStamp {
    path: PathBuf,
    exists: bool,
    len: u64,
    mtime_ns: u128,
}

#[cfg(windows)]
fn secret_file_stamp(path: &Path) -> SecretFileStamp {
    match fs::metadata(path) {
        Ok(meta) => {
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            SecretFileStamp {
                path: path.to_path_buf(),
                exists: true,
                len: meta.len(),
                mtime_ns,
            }
        }
        Err(_) => SecretFileStamp {
            path: path.to_path_buf(),
            exists: false,
            len: 0,
            mtime_ns: 0,
        },
    }
}

#[cfg(windows)]
fn gemini_key_presence_cache() -> &'static Mutex<Option<(SecretFileStamp, bool)>> {
    static CACHE: OnceLock<Mutex<Option<(SecretFileStamp, bool)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

#[cfg(windows)]
fn invalidate_gemini_key_presence_cache() {
    if let Ok(mut slot) = gemini_key_presence_cache().lock() {
        *slot = None;
    }
}

#[cfg(windows)]
const LAN_TOKEN: &str = "lan_sms_token";
#[cfg(windows)]
const IMAP_PASSWORD: &str = "imap_password";
#[cfg(windows)]
const GEMINI_API_KEY: &str = "gemini_api_key";
#[cfg(windows)]
const MAX_STORE_BYTES: usize = 65_536;
#[cfg(not(windows))]
const UNAVAILABLE: &str = "Windows DPAPI is unavailable";

/// Returns an empty string when the secure store is unavailable.
pub fn load_or_create_lan_sms_token() -> String {
    try_load_or_create_lan_sms_token().unwrap_or_default()
}

pub fn try_load_or_create_lan_sms_token() -> Result<String, String> {
    #[cfg(windows)]
    {
        load_token_at(&xz_core::secrets_path(), false)
    }
    #[cfg(not(windows))]
    Err(UNAVAILABLE.into())
}

pub fn rotate_lan_sms_token() -> Result<String, String> {
    #[cfg(windows)]
    {
        load_token_at(&xz_core::secrets_path(), true)
    }
    #[cfg(not(windows))]
    Err(UNAVAILABLE.into())
}

pub fn save_imap_password(password: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        update_secret(&xz_core::secrets_path(), IMAP_PASSWORD, password)
    }
    #[cfg(not(windows))]
    {
        let _ = password;
        Err(UNAVAILABLE.into())
    }
}

pub fn load_imap_password() -> Option<String> {
    #[cfg(windows)]
    {
        let secrets = read_secrets(&xz_core::secrets_path()).ok()?;
        decrypt(secrets.get(IMAP_PASSWORD)?).ok()
    }
    #[cfg(not(windows))]
    None
}

pub fn save_gemini_api_key(key: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        save_gemini_key_at(&xz_core::secrets_path(), key)
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        Err(UNAVAILABLE.into())
    }
}

pub fn load_gemini_api_key() -> Option<String> {
    #[cfg(windows)]
    {
        load_gemini_key_at(&xz_core::secrets_path())
    }
    #[cfg(not(windows))]
    None
}

pub fn has_gemini_api_key() -> bool {
    #[cfg(windows)]
    {
        let path = xz_core::secrets_path();
        let stamp = secret_file_stamp(&path);
        if let Ok(slot) = gemini_key_presence_cache().lock() {
            if let Some((cached_stamp, present)) = slot.as_ref() {
                if *cached_stamp == stamp {
                    return *present;
                }
            }
        }
        let present = load_gemini_key_at(&path).is_some();
        if let Ok(mut slot) = gemini_key_presence_cache().lock() {
            *slot = Some((stamp, present));
        }
        present
    }
    #[cfg(not(windows))]
    {
        load_gemini_api_key().is_some()
    }
}

#[cfg(windows)]
fn save_gemini_key_at(path: &Path, key: &str) -> Result<(), String> {
    let res = update_secret(path, GEMINI_API_KEY, key.trim());
    invalidate_gemini_key_presence_cache();
    res
}

#[cfg(windows)]
fn load_gemini_key_at(path: &Path) -> Option<String> {
    let secrets = read_secrets(path).ok()?;
    decrypt(secrets.get(GEMINI_API_KEY)?)
        .ok()
        .filter(|key| !key.trim().is_empty())
}

fn is_real_lan_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_private() && !matches!(ip.octets(), [192, 168, 56, _])
}

fn lan_ipv4_priority(ip: Ipv4Addr) -> u8 {
    match ip.octets() {
        [192, 168, ..] => 3,
        [10, ..] => 2,
        [172, 16..=31, ..] => 1,
        _ => 0,
    }
}

pub fn detect_local_lan_ipv4() -> String {
    detect_local_lan_ipv4_candidates()
        .into_iter()
        .next()
        .unwrap_or_else(|| "127.0.0.1".into())
}

pub(crate) fn is_shared_ipv4(ip: Ipv4Addr) -> bool {
    matches!(ip.octets(), [100, 64..=127, ..])
}

pub fn detect_tailscale_ipv4() -> Option<String> {
    #[cfg(windows)]
    let candidates = adapter_ipv4_addresses(false);
    #[cfg(not(windows))]
    let candidates = UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            socket.connect("100.100.100.100:80")?;
            socket.local_addr()
        })
        .ok()
        .and_then(|addr| match addr {
            SocketAddr::V4(addr) => Some(*addr.ip()),
            SocketAddr::V6(_) => None,
        });
    candidates
        .into_iter()
        .find(|ip| is_shared_ipv4(*ip))
        .map(|ip| ip.to_string())
}

pub fn detect_local_lan_ipv4_candidates() -> Vec<String> {
    let routed = [
        "8.8.8.8:80",
        "192.168.255.254:80",
        "10.255.255.254:80",
        "172.16.255.254:80",
    ]
    .into_iter()
    .filter_map(|probe| {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect(probe).ok()?;
        match socket.local_addr().ok()? {
            SocketAddr::V4(addr) => Some(*addr.ip()),
            _ => None,
        }
    })
    .collect::<Vec<_>>();
    #[cfg(windows)]
    let mut candidates = adapter_ipv4_addresses(true);
    #[cfg(not(windows))]
    let mut candidates = routed.clone();

    candidates.retain(|ip| is_real_lan_ipv4(*ip));
    candidates.sort_unstable_by_key(|ip| {
        std::cmp::Reverse((lan_ipv4_priority(*ip), routed.first() == Some(ip), *ip))
    });
    candidates.dedup();
    candidates.into_iter().map(|ip| ip.to_string()).collect()
}

#[cfg(windows)]
fn is_virtual_adapter(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "vethernet",
        "hyper-v",
        "wsl",
        "vmware",
        "virtualbox",
        "virtual",
        "tap",
        "tun",
        "clash",
        "tailscale",
        "zerotier",
        "wireguard",
        "loopback",
        "wi-fi direct",
        "openvpn",
        "npcap",
        "docker",
        "vpn",
    ]
    .iter()
    .any(|pattern| name.contains(pattern))
}

#[cfg(windows)]
fn adapter_ipv4_addresses(physical_only: bool) -> Vec<Ipv4Addr> {
    use windows::core::PCWSTR;

    // Prefixes of IP_ADAPTER_ADDRESSES_LH and IP_ADAPTER_UNICAST_ADDRESS_LH.
    #[repr(C)]
    struct Adapter {
        alignment: u64,
        next: *const Adapter,
        adapter_name: *const u8,
        first_unicast: *const Unicast,
        first_anycast: *const c_void,
        first_multicast: *const c_void,
        first_dns_server: *const c_void,
        dns_suffix: PCWSTR,
        description: PCWSTR,
        friendly_name: PCWSTR,
        physical_address: [u8; 8],
        physical_address_length: u32,
        flags: u32,
        mtu: u32,
        if_type: u32,
        oper_status: u32,
    }

    #[repr(C)]
    struct Unicast {
        alignment: u64,
        next: *const Unicast,
        address: *const SockaddrIn,
        length: i32,
        prefix_origin: i32,
        suffix_origin: i32,
        dad_state: i32,
    }

    #[repr(C)]
    struct SockaddrIn {
        family: u16,
        port: u16,
        address: [u8; 4],
        padding: [u8; 8],
    }

    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetAdaptersAddresses(
            family: u32,
            flags: u32,
            reserved: *const c_void,
            addresses: *mut Adapter,
            size: *mut u32,
        ) -> u32;
    }

    const AF_INET: u16 = 2;
    const SKIP_UNUSED_ADDRESSES: u32 = 0x0e;
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    let mut size = 15_000u32;
    for _ in 0..3 {
        // The native linked records contain 64-bit aligned unions.
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        let head = buffer.as_mut_ptr().cast::<Adapter>();
        match unsafe {
            GetAdaptersAddresses(
                AF_INET.into(),
                SKIP_UNUSED_ADDRESSES,
                null(),
                head,
                &mut size,
            )
        } {
            ERROR_BUFFER_OVERFLOW => continue,
            0 => {}
            _ => break,
        }
        let mut result = Vec::new();
        let mut current = head.cast_const();
        // Windows owns the structure layout and initializes all pointers into this buffer.
        while let Some(adapter) = unsafe { current.as_ref() } {
            current = adapter.next;
            // LAN selection keeps its Ethernet/Wi-Fi preference. CGNAT also scans virtual links.
            if adapter.oper_status != 1
                || (physical_only
                    && (!matches!(adapter.if_type, 6 | 71)
                        || [adapter.friendly_name, adapter.description]
                            .into_iter()
                            .any(|name| {
                                !name.is_null()
                                    && unsafe { name.to_string() }
                                        .is_ok_and(|name| is_virtual_adapter(&name))
                            })))
            {
                continue;
            }
            let mut current = adapter.first_unicast;
            while let Some(unicast) = unsafe { current.as_ref() } {
                current = unicast.next;
                if unicast.length < std::mem::size_of::<SockaddrIn>() as i32
                    || !matches!(unicast.dad_state, 3 | 4)
                {
                    continue;
                }
                if let Some(addr) =
                    unsafe { unicast.address.as_ref() }.filter(|addr| addr.family == AF_INET)
                {
                    result.push(Ipv4Addr::from(addr.address));
                }
            }
        }
        return result;
    }
    Vec::new()
}

#[cfg(windows)]
fn load_token_at(path: &Path, rotate: bool) -> Result<String, String> {
    // The Settings and tray processes can write independently.
    let _lock = lock_store(path)?;
    let mut secrets = read_secrets(path)?;
    if let Some(blob) = secrets.get(LAN_TOKEN).filter(|_| !rotate) {
        let token = decrypt(blob)?;
        return if valid_token(&token) {
            Ok(token)
        } else {
            Err("Stored LAN SMS token is invalid".into())
        };
    }
    let token = random_token()?;
    secrets.insert(LAN_TOKEN.into(), encrypt(&token)?);
    write_secrets(path, &secrets)?;
    Ok(token)
}

#[cfg(windows)]
fn valid_token(token: &str) -> bool {
    token.len() == 32
        && token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

#[cfg(windows)]
fn update_secret(path: &Path, name: &str, value: &str) -> Result<(), String> {
    if value.len() > 4096 {
        return Err("Secret exceeds the size limit".into());
    }
    let _lock = lock_store(path)?;
    let mut secrets = read_secrets(path)?;
    if value.is_empty() {
        secrets.remove(name);
    } else {
        secrets.insert(name.into(), encrypt(value)?);
    }
    write_secrets(path, &secrets)
}

#[cfg(windows)]
fn lock_store(path: &Path) -> Result<File, String> {
    let parent = path.parent().ok_or("Missing secrets directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    Ok(lock)
}

#[cfg(windows)]
fn read_secrets(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut text = String::new();
    file.take(MAX_STORE_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() > MAX_STORE_BYTES {
        return Err("Secrets store exceeds the size limit".into());
    }
    let mut result = BTreeMap::new();
    // This store writes only TOML bare keys and quoted base64 strings.
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line.split_once('=').ok_or("Invalid secrets entry")?;
        let name = name.trim();
        let value = value
            .trim()
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .ok_or("Invalid secrets blob")?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || value.is_empty()
            || !value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'='))
            || result.insert(name.into(), value.into()).is_some()
        {
            return Err("Invalid secrets entry".into());
        }
    }
    Ok(result)
}

#[cfg(windows)]
fn write_secrets(path: &Path, secrets: &BTreeMap<String, String>) -> Result<(), String> {
    let size: usize = secrets
        .iter()
        .map(|(name, value)| name.len() + value.len() + 6)
        .sum();
    if size > MAX_STORE_BYTES {
        return Err("Secrets store exceeds the size limit".into());
    }
    let temp = path.with_extension(format!("{}.tmp", random_token()?));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|e| e.to_string())?;
    let written = (|| {
        for (name, value) in secrets {
            writeln!(&mut file, "{name} = \"{value}\"")?;
        }
        file.sync_all()
    })();
    drop(file);
    let result = written.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result.map_err(|e| e.to_string())
}

#[cfg(windows)]
fn random_token() -> Result<String, String> {
    let mut bytes = [0; 24];
    fill_random(&mut bytes)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(windows)]
pub(crate) fn fill_random(bytes: &mut [u8]) -> Result<(), String> {
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(format!("Windows random generator failed (0x{status:08x})"));
    }
    Ok(())
}

#[cfg(windows)]
fn encrypt(value: &str) -> Result<String, String> {
    dpapi(value.as_bytes(), true).map(|blob| STANDARD.encode(blob))
}

#[cfg(windows)]
fn decrypt(value: &str) -> Result<String, String> {
    let encrypted = STANDARD
        .decode(value)
        .map_err(|_| "Invalid encrypted secret")?;
    String::from_utf8(dpapi(&encrypted, false)?).map_err(|_| "Invalid secret encoding".into())
}

#[cfg(windows)]
fn dpapi(bytes: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 1;
    let input = Blob {
        len: bytes
            .len()
            .try_into()
            .map_err(|_| "Secret exceeds the size limit")?,
        data: bytes.as_ptr().cast_mut(),
    };
    let mut output = Blob {
        len: 0,
        data: null_mut(),
    };
    let success = unsafe {
        if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if success == 0 {
        return Err(format!(
            "Windows DPAPI failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    if output.data.is_null() {
        return Ok(Vec::new());
    }
    // DPAPI allocates this memory with LocalAlloc and transfers ownership.
    let value = unsafe {
        let value = std::slice::from_raw_parts(output.data, output.len as usize).to_vec();
        if !protect {
            for index in 0..output.len as usize {
                output.data.add(index).write_volatile(0);
            }
        }
        LocalFree(output.data.cast());
        value
    };
    Ok(value)
}

#[cfg(windows)]
#[repr(C)]
struct Blob {
    len: u32,
    data: *mut u8,
}

#[cfg(windows)]
#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        input: *const Blob,
        description: *const u16,
        entropy: *const Blob,
        reserved: *const c_void,
        prompt: *const c_void,
        flags: u32,
        output: *mut Blob,
    ) -> i32;
    fn CryptUnprotectData(
        input: *const Blob,
        description: *mut *mut u16,
        entropy: *const Blob,
        reserved: *const c_void,
        prompt: *const c_void,
        flags: u32,
        output: *mut Blob,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(algorithm: *mut c_void, buffer: *mut u8, len: u32, flags: u32) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn lan_address_selection_excludes_reserved_and_known_virtual_networks() {
        for ip in [
            "198.18.0.1",
            "198.19.0.1",
            "169.254.20.4",
            "127.0.0.1",
            "192.168.56.1",
            "100.64.0.1",
        ] {
            assert!(!is_real_lan_ipv4(ip.parse().unwrap()), "{ip}");
        }
        let wifi = "192.168.1.20".parse().unwrap();
        let office = "172.18.1.20".parse().unwrap();
        assert!(is_real_lan_ipv4(wifi) && is_real_lan_ipv4(office));
        assert!(lan_ipv4_priority(wifi) > lan_ipv4_priority(office));
        for name in [
            "vEthernet (WSL)",
            "Hyper-V Ethernet",
            "VirtualBox Host-Only",
            "VMware Network Adapter",
            "Clash TUN",
            "Tailscale Tunnel",
            "ZeroTier",
            "Wi-Fi Direct Virtual Adapter",
        ] {
            assert!(is_virtual_adapter(name), "{name}");
        }
        assert!(!is_virtual_adapter("Intel(R) Wi-Fi 6 AX201"));
        for candidate in detect_local_lan_ipv4_candidates() {
            assert!(is_real_lan_ipv4(candidate.parse().unwrap()), "{candidate}");
        }
    }

    #[test]
    fn dpapi_round_trips_random_token_and_unicode_password() {
        let token = random_token().unwrap();
        assert!(valid_token(&token));
        assert_ne!(token, random_token().unwrap());
        let password = "邮件-🔒-test";
        let encrypted = encrypt(password).unwrap();
        assert!(!encrypted.contains(password));
        assert_eq!(decrypt(&encrypted).unwrap(), password);
        assert!(decrypt("not DPAPI data").is_err());
    }

    #[test]
    fn secrets_writes_replace_only_the_requested_value() {
        let dir = std::env::temp_dir().join(format!("xz-secrets-test-{}", random_token().unwrap()));
        let path = dir.join("secrets.toml");
        let token = load_token_at(&path, false).unwrap();
        assert_eq!(load_token_at(&path, false).unwrap(), token);
        update_secret(&path, IMAP_PASSWORD, "example-app-password").unwrap();
        save_gemini_key_at(&path, "  sample-test-key  ").unwrap();
        assert_eq!(
            load_gemini_key_at(&path).as_deref(),
            Some("sample-test-key")
        );
        assert!(!std::fs::read_to_string(&path)
            .unwrap()
            .contains("sample-test-key"));
        save_gemini_key_at(&path, " \t ").unwrap();
        assert!(load_gemini_key_at(&path).is_none());
        assert!(!std::fs::read_to_string(&path)
            .unwrap()
            .contains("example-app-password"));
        assert_ne!(load_token_at(&path, true).unwrap(), token);
        assert_eq!(
            read_secrets(&path)
                .unwrap()
                .get(IMAP_PASSWORD)
                .map(|blob| decrypt(blob).unwrap())
                .as_deref(),
            Some("example-app-password")
        );
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(path.with_extension("lock")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
