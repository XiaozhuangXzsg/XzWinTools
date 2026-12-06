use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::IpAddr,
};

const MAX_RESPONSE: usize = 256 * 1024;
const MAX_UNSEEN: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapMessage {
    pub uid_validity: u32,
    pub uid: u32,
    pub from: String,
    pub subject: String,
    pub date: String,
    pub body: String,
}

pub fn test_imap_connection(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
) -> Result<String, String> {
    let (mut session, _) = open_inbox(host, port, user, password)?;
    let _ = session.command("LOGOUT");
    Ok("Connected to IMAPS and selected INBOX".into())
}

pub fn poll_imap(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
) -> Result<Vec<ImapMessage>, String> {
    let (mut session, uid_validity) = open_inbox(host, port, user, password)?;
    let mut ids: Vec<u32> = session
        .command("UID SEARCH UNSEEN")?
        .iter()
        .flat_map(|part| {
            let mut fields = part.line.split_ascii_whitespace();
            if fields.next() == Some("*")
                && fields
                    .next()
                    .is_some_and(|name| name.eq_ignore_ascii_case("SEARCH"))
            {
                Some(fields.filter_map(|uid| uid.parse::<u32>().ok()))
            } else {
                None
            }
        })
        .flatten()
        .filter(|&uid| uid != 0)
        .collect();
    ids.sort_unstable();
    ids.dedup();

    let mut messages = Vec::new();
    for &uid in &ids[ids.len().saturating_sub(MAX_UNSEEN)..] {
        let response = session.command(&format!(
            "UID FETCH {uid} (UID BODY.PEEK[HEADER.FIELDS (FROM SUBJECT DATE CONTENT-TYPE CONTENT-TRANSFER-ENCODING)] BODY.PEEK[TEXT]<0.4096>)"
        ))?;
        if let Some(message) = parse_message(uid_validity, uid, &response) {
            messages.push(message);
        }
    }
    let _ = session.command("LOGOUT");
    Ok(messages)
}

fn open_inbox(
    host: &str,
    port: u16,
    user: &str,
    password: &str,
) -> Result<(Session<impl Read + Write>, u32), String> {
    let host = host.trim();
    if host.is_empty()
        || host.len() > 253
        || port == 0
        || (host.parse::<IpAddr>().is_err()
            && !host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-')))
    {
        return Err("Invalid IMAP host or port".into());
    }

    let user = quote_imap(user)?;
    let password = quote_imap(password)?;
    let transport = platform::connect(host, port)?;
    let mut session = Session {
        stream: BufReader::new(transport),
        next_tag: 0,
    };
    let greeting = read_line(&mut session.stream, MAX_RESPONSE)?;
    let mut fields = greeting.split_ascii_whitespace();
    if fields.next() != Some("*") {
        return Err("Invalid IMAP greeting".into());
    }
    match fields.next().map(str::to_ascii_uppercase).as_deref() {
        Some("OK") => {
            session
                .command(&format!("LOGIN {user} {password}"))
                .map_err(|error| format!("IMAP LOGIN failed: {error}"))?;
        }
        Some("PREAUTH") => {}
        _ => return Err("IMAP server refused the session".into()),
    }

    let response = session
        .command("SELECT INBOX")
        .map_err(|error| format!("Cannot select IMAP INBOX: {error}"))?;
    let uid_validity = response
        .iter()
        .find_map(|part| {
            let text = part.line.to_ascii_uppercase();
            let field = text.split_once("[UIDVALIDITY ")?.1.split_once(']')?.0;
            field.parse::<u32>().ok().filter(|value| *value != 0)
        })
        .ok_or("IMAP INBOX response omitted UIDVALIDITY")?;
    Ok((session, uid_validity))
}

fn quote_imap(value: &str) -> Result<String, String> {
    if value.is_empty() || value.len() > 4096 || value.chars().any(char::is_control) {
        return Err("IMAP credentials are empty, too long, or contain control characters".into());
    }
    let mut result = String::with_capacity(value.len() + 2);
    result.push('"');
    for c in value.chars() {
        if matches!(c, '\\' | '"') {
            result.push('\\');
        }
        result.push(c);
    }
    result.push('"');
    Ok(result)
}

struct Session<T> {
    stream: BufReader<T>,
    next_tag: u32,
}

impl<T: Read + Write> Session<T> {
    fn command(&mut self, command: &str) -> Result<Vec<ResponsePart>, String> {
        self.next_tag += 1;
        let tag = format!("A{:03}", self.next_tag);
        write!(self.stream.get_mut(), "{tag} {command}\r\n").map_err(|e| e.to_string())?;
        read_response(&mut self.stream, &tag)
    }
}

#[derive(Debug)]
struct ResponsePart {
    line: String,
    literal: Option<Vec<u8>>,
}

fn read_line(reader: &mut impl BufRead, limit: usize) -> Result<String, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64)
        .read_until(b'\n', &mut bytes)
        .map_err(|e| e.to_string())?;
    if !bytes.ends_with(b"\r\n") {
        return Err("Truncated or oversized IMAP response line".into());
    }
    bytes.truncate(bytes.len() - 2);
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn read_response(reader: &mut impl BufRead, tag: &str) -> Result<Vec<ResponsePart>, String> {
    let mut parts = Vec::new();
    let mut budget = MAX_RESPONSE;
    loop {
        let line = read_line(reader, budget)?;
        budget = budget.saturating_sub(line.len() + 2);
        let mut fields = line.split_ascii_whitespace();
        if fields.next() == Some(tag) {
            if fields
                .next()
                .is_some_and(|status| status.eq_ignore_ascii_case("OK"))
            {
                parts.push(ResponsePart {
                    line,
                    literal: None,
                });
                return Ok(parts);
            }
            return Err("Server rejected the IMAP command".into());
        }
        let literal = if let Some((_, length)) = line
            .strip_suffix('}')
            .and_then(|line| line.rsplit_once('{'))
        {
            let length = length
                .trim_end_matches('+')
                .parse::<usize>()
                .map_err(|_| "Invalid IMAP literal size")?;
            if length > budget {
                return Err("IMAP response exceeds the size limit".into());
            }
            budget -= length;
            let mut data = vec![0; length];
            reader.read_exact(&mut data).map_err(|e| e.to_string())?;
            Some(data)
        } else {
            None
        };
        parts.push(ResponsePart { line, literal });
    }
}

fn parse_message(uid_validity: u32, uid: u32, parts: &[ResponsePart]) -> Option<ImapMessage> {
    let mut headers = None;
    let mut body = None;
    for part in parts {
        if let Some(literal) = &part.literal {
            let position = part.line.to_ascii_uppercase();
            if position.contains("BODY[HEADER.FIELDS ") {
                headers = Some(literal.as_slice());
            } else if position.contains("BODY[TEXT]") {
                body = Some(literal.as_slice());
            }
        }
    }
    let headers = parse_headers(headers?);
    let get = |name| headers.get(name).map_or("", String::as_str);
    Some(ImapMessage {
        uid_validity,
        uid,
        from: decode_header(get("from")),
        subject: decode_header(get("subject")),
        date: decode_header(get("date")),
        body: preview_body(
            body.unwrap_or_default(),
            get("content-type"),
            get("content-transfer-encoding"),
            0,
        ),
    })
}

fn parse_headers(raw: &[u8]) -> BTreeMap<String, String> {
    let input = String::from_utf8_lossy(raw);
    let mut headers = BTreeMap::<String, String>::new();
    let mut field = String::new();
    for line in input.lines() {
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let Some(value) = headers.get_mut(&field) {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((name, value)) = line.split_once(':') {
            field = name.to_ascii_lowercase();
            headers.insert(field.clone(), value.trim().into());
        }
    }
    headers
}

fn decode_header(value: &str) -> String {
    let mut pending = value;
    let mut output = String::new();
    let mut previous_encoded = false;
    while let Some(start) = pending.find("=?") {
        let (prefix, candidate) = pending.split_at(start);
        if let Some((end, decoded)) = decode_header_word(candidate) {
            if !previous_encoded || !prefix.bytes().all(|c| c.is_ascii_whitespace()) {
                output.push_str(prefix);
            }
            output.push_str(&decoded);
            pending = &candidate[end..];
            previous_encoded = true;
        } else {
            output.push_str(prefix);
            output.push_str("=?");
            pending = &candidate[2..];
            previous_encoded = false;
        }
    }
    output.push_str(pending);
    output
}

fn decode_header_word(word: &str) -> Option<(usize, String)> {
    let (charset, remainder) = word.strip_prefix("=?")?.split_once('?')?;
    let (encoding, remainder) = remainder.split_once('?')?;
    let encoded = remainder.split_once("?=")?.0;
    if !charset.eq_ignore_ascii_case("utf-8") && !charset.eq_ignore_ascii_case("us-ascii") {
        return None;
    }
    let decoded = if encoding.eq_ignore_ascii_case("b") {
        STANDARD.decode(encoded).ok()?
    } else if encoding.eq_ignore_ascii_case("q") {
        decode_quoted_printable(encoded.as_bytes(), true)?
    } else {
        return None;
    };
    let length = 6 + charset.len() + encoding.len() + encoded.len();
    Some((length, String::from_utf8(decoded).ok()?))
}

fn decode_quoted_printable(mut input: &[u8], header: bool) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(input.len());
    while let Some((&byte, rest)) = input.split_first() {
        if header && byte == b'_' {
            output.push(b' ');
            input = rest;
        } else if byte != b'=' {
            output.push(byte);
            input = rest;
        } else if !header && rest.starts_with(b"\r\n") {
            input = &rest[2..];
        } else if !header && rest.starts_with(b"\n") {
            input = &rest[1..];
        } else if let [high, low, tail @ ..] = rest {
            let decoded = (char::from(*high)
                .to_digit(16)
                .zip(char::from(*low).to_digit(16)))
            .map(|(high, low)| (high * 16 + low) as u8);
            match decoded {
                Some(value) => {
                    output.push(value);
                    input = tail;
                }
                None if !header => {
                    output.push(byte);
                    input = rest;
                }
                None => return None,
            }
        } else {
            return (!header).then_some(output);
        }
    }
    Some(output)
}

fn preview_body(raw: &[u8], content_type: &str, transfer_encoding: &str, depth: usize) -> String {
    let mime_type = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if mime_type.starts_with("multipart/") {
        return multipart_preview(raw, content_type, depth);
    }
    if !mime_type.is_empty() && mime_type != "text/plain" && mime_type != "text/html" {
        return String::new();
    }
    let decoded = if transfer_encoding.eq_ignore_ascii_case("base64") {
        let mut compact: Vec<u8> = raw
            .iter()
            .copied()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        // BODY[TEXT] may end partway through a base64 quantum.
        compact.truncate(compact.len() / 4 * 4);
        STANDARD.decode(compact).unwrap_or_default()
    } else if transfer_encoding.eq_ignore_ascii_case("quoted-printable") {
        decode_quoted_printable(raw, false).unwrap_or_default()
    } else {
        raw.to_vec()
    };
    let text = String::from_utf8_lossy(&decoded);
    if mime_type == "text/html" {
        text_from_html(&text)
    } else {
        text.into_owned()
    }
}

fn multipart_preview(raw: &[u8], content_type: &str, depth: usize) -> String {
    if depth >= 3 {
        return String::new();
    }
    let boundary = content_type.split(';').skip(1).find_map(|part| {
        let (name, value) = part.trim().split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("boundary")
            .then(|| value.trim().trim_matches('"'))
    });
    let Some(boundary) = boundary.filter(|value| !value.is_empty() && value.len() <= 70) else {
        return String::new();
    };
    let mark = format!("--{boundary}");
    let input = String::from_utf8_lossy(raw);
    let mut results = Vec::new();
    let mut start = None;
    let mut offset = 0;
    for line in input.split_inclusive('\n') {
        let delimiter = line.trim_end_matches(['\r', '\n', '\t', ' ']);
        if delimiter == mark || delimiter.strip_suffix("--") == Some(mark.as_str()) {
            if let Some(begin) = start {
                results.push(&input[begin..offset]);
            }
            if delimiter != mark {
                break;
            }
            start = Some(offset + line.len());
        }
        offset += line.len();
    }
    if offset == input.len() {
        if let Some(begin) = start {
            results.push(&input[begin..]);
        }
    }

    results
        .into_iter()
        .filter_map(|section| {
            let (header, body) = section
                .split_once("\r\n\r\n")
                .or_else(|| section.split_once("\n\n"))?;
            let headers = parse_headers(header.as_bytes());
            let get = |name| headers.get(name).map_or("", String::as_str);
            if get("content-disposition")
                .to_ascii_lowercase()
                .starts_with("attachment")
            {
                return None;
            }
            Some(preview_body(
                body.as_bytes(),
                get("content-type"),
                get("content-transfer-encoding"),
                depth + 1,
            ))
        })
        .filter(|value| !value.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn text_from_html(mut input: &str) -> String {
    let mut output = String::new();
    let mut blocked = None;
    while let Some((text, tail)) = input.split_once('<') {
        if blocked.is_none() {
            output.push_str(&decode_html_entities(text));
        }
        if let Some(comment) = tail.strip_prefix("!--") {
            let Some((_, rest)) = comment.split_once("-->") else {
                return output.trim().into();
            };
            input = rest;
            continue;
        }
        let Some(end) = html_tag_end(tail) else {
            return output.trim().into();
        };
        let tag = &tail[..end];
        input = &tail[end + 1..];
        let name_end = tag
            .find(|c: char| c.is_ascii_whitespace() || (c == '/' && !tag.starts_with('/')))
            .unwrap_or(tag.len());
        let name = tag[..name_end].trim_end_matches('/').to_ascii_lowercase();
        if let Some(blocked_name) = blocked {
            if name.strip_prefix('/') == Some(blocked_name) {
                blocked = None;
            }
            continue;
        }
        match name.as_str() {
            "script" => blocked = Some("script"),
            "style" => blocked = Some("style"),
            "br" | "p" | "/p" | "div" | "/div" | "li" | "/li" | "tr" | "/tr" | "td" | "/td" => {
                output.push(' ');
            }
            "a" => {
                if let Some(href) = html_href(&tag[name_end..]) {
                    let href = decode_html_entities(href);
                    if href
                        .get(..8)
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
                    {
                        output.push(' ');
                        output.push_str(&href);
                        output.push(' ');
                    }
                }
            }
            _ => {}
        }
    }
    if blocked.is_none() {
        output.push_str(&decode_html_entities(input));
    }
    output.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn html_tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (index, c) in tag.char_indices() {
        match c {
            '>' if quote.is_none() => return Some(index),
            '\'' | '"' if quote == Some(c) => quote = None,
            '\'' | '"' if quote.is_none() => quote = Some(c),
            _ => {}
        }
    }
    None
}

fn html_href(attributes: &str) -> Option<&str> {
    let mut rest = attributes.trim_start();
    while !rest.is_empty() {
        let end = rest
            .find(|c: char| c == '=' || c.is_ascii_whitespace())
            .unwrap_or(rest.len());
        let name = &rest[..end];
        rest = rest[end..].trim_start();
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        rest = value.trim_start();
        let value = if let Some(quote) = rest.chars().next().filter(|c| matches!(c, '\'' | '"')) {
            let (value, tail) = rest[1..].split_once(quote)?;
            rest = tail.trim_start();
            value
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let value = &rest[..end];
            rest = rest[end..].trim_start();
            value
        };
        if name.eq_ignore_ascii_case("href") {
            return Some(value);
        }
    }
    None
}

fn decode_html_entities(mut input: &str) -> String {
    let mut output = String::new();
    while let Some((prefix, rest)) = input.split_once('&') {
        output.push_str(prefix);
        let decoded = rest[..rest.floor_char_boundary(12)]
            .split_once(';')
            .and_then(|(entity, _)| {
                let c = match entity {
                    "nbsp" => ' ',
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => {
                        let digits = entity.strip_prefix('#')?;
                        let code = if let Some(hex) = digits.strip_prefix(['x', 'X']) {
                            u32::from_str_radix(hex, 16).ok()?
                        } else {
                            digits.parse::<u32>().ok()?
                        };
                        char::from_u32(code)?
                    }
                };
                Some((c, entity.len()))
            });
        if let Some((c, entity_len)) = decoded {
            output.push(c);
            input = &rest[entity_len + 1..];
        } else {
            output.push('&');
            input = rest;
        }
    }
    output.push_str(input);
    output
}

#[cfg(not(windows))]
mod platform {
    pub(super) fn connect(_: &str, _: u16) -> Result<std::io::Cursor<Vec<u8>>, String> {
        Err("Windows Schannel is unavailable".into())
    }
}

#[cfg(windows)]
mod platform {
    use std::{
        ffi::c_void,
        io::{self, Read, Write},
        net::{TcpStream, ToSocketAddrs},
        ptr::{null, null_mut},
        time::{Duration, Instant},
    };

    const IO_TIMEOUT: Duration = Duration::from_secs(8);
    const SESSION_TIMEOUT: Duration = Duration::from_secs(60);
    const MAX_TLS_INPUT: usize = 256 * 1024;
    const SEC_I_CONTINUE_NEEDED: i32 = 0x0009_0312;
    const SEC_I_CONTEXT_EXPIRED: i32 = 0x0009_0317;
    const SEC_I_RENEGOTIATE: i32 = 0x0009_0321;
    const SEC_E_INCOMPLETE_MESSAGE: i32 = 0x8009_0318_u32 as i32;
    const SECBUFFER_EMPTY: u32 = 0;
    const SECBUFFER_DATA: u32 = 1;
    const SECBUFFER_TOKEN: u32 = 2;
    const SECBUFFER_EXTRA: u32 = 5;
    const SECBUFFER_STREAM_TRAILER: u32 = 6;
    const SECBUFFER_STREAM_HEADER: u32 = 7;
    const SECBUFFER_ATTRMASK: u32 = 0xf000_0000;

    pub(super) fn connect(host: &str, port: u16) -> Result<SChannel, String> {
        let addresses = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("IMAP DNS lookup failed: {e}"))?;
        let mut last_error = None;
        for address in addresses.take(3) {
            let socket = match TcpStream::connect_timeout(&address, IO_TIMEOUT) {
                Ok(socket) => socket,
                Err(error) => {
                    last_error = Some(error);
                    continue;
                }
            };
            return SChannel::new(socket, host).map_err(|error| error.to_string());
        }
        let error =
            last_error.map_or_else(|| "no address for the server".into(), |e| e.to_string());
        Err(format!("IMAPS connection failed: {error}"))
    }

    pub(super) struct SChannel {
        socket: TcpStream,
        credential: Handle,
        context: Handle,
        hostname: Vec<u16>,
        deadline: Instant,
        encrypted: Vec<u8>,
        plaintext: Vec<u8>,
        plaintext_offset: usize,
        closed: bool,
        sizes: StreamSizes,
    }

    impl SChannel {
        fn new(socket: TcpStream, host: &str) -> io::Result<Self> {
            let mut tls = Self {
                socket,
                credential: Handle::INVALID,
                context: Handle::INVALID,
                hostname: host.encode_utf16().chain([0]).collect(),
                deadline: Instant::now() + SESSION_TIMEOUT,
                encrypted: Vec::new(),
                plaintext: Vec::new(),
                plaintext_offset: 0,
                closed: false,
                sizes: StreamSizes::default(),
            };
            tls.acquire_credentials()?;
            tls.handshake()?;
            Ok(tls)
        }

        fn acquire_credentials(&mut self) -> io::Result<()> {
            const SECPKG_CRED_OUTBOUND: u32 = 2;
            const SCH_CRED_NO_DEFAULT_CREDS: u32 = 0x10;
            const SCH_CRED_AUTO_CRED_VALIDATION: u32 = 0x20;
            const SCH_USE_STRONG_CRYPTO: u32 = 0x0040_0000;
            const FLAGS: u32 =
                SCH_CRED_NO_DEFAULT_CREDS | SCH_CRED_AUTO_CRED_VALIDATION | SCH_USE_STRONG_CRYPTO;
            const LEGACY_PROTOCOLS: u32 = 0x2 | 0x8 | 0x20 | 0x80 | 0x200;
            const TLS_1_2_CLIENT: u32 = 0x800;

            let requested_protocols = TlsParameters {
                disabled_protocols: LEGACY_PROTOCOLS,
                ..TlsParameters::default()
            };
            let modern = ModernCredentials {
                version: 5,
                flags: FLAGS,
                params_count: 1,
                params: &requested_protocols,
                ..ModernCredentials::default()
            };
            let legacy = LegacyCredentials {
                version: 4,
                protocols: TLS_1_2_CLIENT,
                flags: FLAGS,
                ..LegacyCredentials::default()
            };
            let package: Vec<u16> = "Microsoft Unified Security Protocol Provider"
                .encode_utf16()
                .chain([0])
                .collect();
            // Older Windows 10 releases understand only the legacy credential structure.
            let mut acquire = |params| unsafe {
                AcquireCredentialsHandleW(
                    null(),
                    package.as_ptr(),
                    SECPKG_CRED_OUTBOUND,
                    null(),
                    params,
                    None,
                    null(),
                    &mut self.credential,
                    null_mut(),
                )
            };
            if acquire((&modern as *const ModernCredentials).cast()) == 0 {
                return Ok(());
            }
            let status = acquire((&legacy as *const LegacyCredentials).cast());
            if status == 0 {
                Ok(())
            } else {
                Err(status_error("Schannel credentials", status))
            }
        }

        fn handshake(&mut self) -> io::Result<()> {
            const ISC_REQ_REPLAY_DETECT: u32 = 0x4;
            const ISC_REQ_SEQUENCE_DETECT: u32 = 0x8;
            const ISC_REQ_CONFIDENTIALITY: u32 = 0x10;
            const ISC_REQ_ALLOCATE_MEMORY: u32 = 0x100;
            const ISC_REQ_STREAM: u32 = 0x8000;
            const FLAGS: u32 = ISC_REQ_REPLAY_DETECT
                | ISC_REQ_SEQUENCE_DETECT
                | ISC_REQ_CONFIDENTIALITY
                | ISC_REQ_ALLOCATE_MEMORY
                | ISC_REQ_STREAM;
            const SECPKG_ATTR_STREAM_SIZES: u32 = 4;

            loop {
                let context = &mut self.context as *mut Handle;
                let first_call = !self.context.valid();
                let mut input = [
                    Buffer::from_slice(SECBUFFER_TOKEN, &mut self.encrypted),
                    Buffer::empty(SECBUFFER_EMPTY),
                ];
                let mut output = [Buffer::empty(SECBUFFER_TOKEN)];
                let input_descriptor = Descriptor::new(&mut input);
                let mut attrs = 0;
                let status = unsafe {
                    InitializeSecurityContextW(
                        &self.credential,
                        if first_call { null() } else { context },
                        self.hostname.as_ptr(),
                        FLAGS,
                        0,
                        0,
                        if first_call {
                            null()
                        } else {
                            &input_descriptor
                        },
                        0,
                        context,
                        &mut Descriptor::new(&mut output),
                        &mut attrs,
                        null_mut(),
                    )
                };

                // ISC_REQ_ALLOCATE_MEMORY gives the caller ownership of the output token.
                let token = OwnedToken(&output[0]);
                if !token.0.data.is_null() && token.0.len != 0 && status >= 0 {
                    self.socket
                        .set_write_timeout(Some(self.remaining_timeout()?))?;
                    self.socket.write_all(unsafe { token.0.bytes() })?;
                }

                match status {
                    0 | SEC_I_CONTINUE_NEEDED => {
                        let extra = input
                            .iter()
                            .find(|b| b.kind() == SECBUFFER_EXTRA)
                            .map_or(0, |b| b.len as usize);
                        self.keep_encrypted_tail(extra)?;
                        if status == 0 {
                            break;
                        }
                        if self.encrypted.is_empty() {
                            self.receive()?;
                        }
                    }
                    SEC_E_INCOMPLETE_MESSAGE => self.receive()?,
                    _ => return Err(status_error("Schannel handshake", status)),
                }
            }
            let status = unsafe {
                QueryContextAttributesW(
                    &self.context,
                    SECPKG_ATTR_STREAM_SIZES,
                    (&mut self.sizes as *mut StreamSizes).cast(),
                )
            };
            if status != 0 {
                return Err(status_error("Schannel stream sizes", status));
            }
            let overhead = u64::from(self.sizes.header) + u64::from(self.sizes.trailer);
            if self.sizes.max_message == 0
                || overhead + u64::from(self.sizes.max_message) > MAX_TLS_INPUT as u64
            {
                return Err(io::Error::other("Invalid Schannel stream sizes"));
            }
            Ok(())
        }

        fn receive(&mut self) -> io::Result<()> {
            let mut chunk = [0; 8192];
            self.socket
                .set_read_timeout(Some(self.remaining_timeout()?))?;
            let len = self.socket.read(&mut chunk)?;
            if len == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "IMAPS transport closed",
                ));
            }
            if self.encrypted.len() + len > MAX_TLS_INPUT {
                return Err(io::Error::other("Schannel input exceeds the size limit"));
            }
            self.encrypted.extend_from_slice(&chunk[..len]);
            Ok(())
        }

        fn remaining_timeout(&self) -> io::Result<Duration> {
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "IMAPS session timed out",
                ));
            }
            Ok(remaining.min(IO_TIMEOUT))
        }

        fn keep_encrypted_tail(&mut self, extra: usize) -> io::Result<()> {
            let consumed = self
                .encrypted
                .len()
                .checked_sub(extra)
                .ok_or_else(|| io::Error::other("Invalid Schannel extra bytes"))?;
            self.encrypted.copy_within(consumed.., 0);
            self.encrypted.truncate(extra);
            Ok(())
        }

        fn decrypt_record(&mut self) -> io::Result<()> {
            if self.encrypted.is_empty() {
                self.receive()?;
            }
            loop {
                let mut buffers = [
                    Buffer::from_slice(SECBUFFER_DATA, &mut self.encrypted),
                    Buffer::empty(SECBUFFER_EMPTY),
                    Buffer::empty(SECBUFFER_EMPTY),
                    Buffer::empty(SECBUFFER_EMPTY),
                ];
                let status = unsafe {
                    DecryptMessage(
                        &self.context,
                        &mut Descriptor::new(&mut buffers),
                        0,
                        null_mut(),
                    )
                };
                match status {
                    SEC_E_INCOMPLETE_MESSAGE => self.receive()?,
                    SEC_I_CONTEXT_EXPIRED => {
                        self.closed = true;
                        return Ok(());
                    }
                    0 | SEC_I_RENEGOTIATE => {
                        let extra = buffers
                            .iter()
                            .find(|b| b.kind() == SECBUFFER_EXTRA)
                            .map_or(0, |b| b.len as usize);
                        self.plaintext.clear();
                        self.plaintext_offset = 0;
                        for buffer in buffers
                            .iter()
                            .filter(|b| b.kind() == SECBUFFER_DATA && b.len != 0)
                        {
                            // Schannel points back into the live ciphertext buffer.
                            self.plaintext.extend_from_slice(unsafe { buffer.bytes() });
                        }
                        self.keep_encrypted_tail(extra)?;
                        if status == SEC_I_RENEGOTIATE {
                            self.handshake()?;
                        }
                        return Ok(());
                    }
                    _ => return Err(status_error("Schannel decrypt", status)),
                }
            }
        }
    }

    impl Read for SChannel {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            while self.plaintext_offset == self.plaintext.len() && !self.closed {
                self.decrypt_record()?;
            }
            let len = buf.len().min(self.plaintext.len() - self.plaintext_offset);
            buf[..len].copy_from_slice(
                &self.plaintext[self.plaintext_offset..self.plaintext_offset + len],
            );
            self.plaintext_offset += len;
            Ok(len)
        }
    }

    impl Write for SChannel {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let len = bytes.len().min(self.sizes.max_message as usize);
            if len == 0 {
                return Ok(0);
            }
            let mut header = vec![0; self.sizes.header as usize];
            let mut body = bytes[..len].to_vec();
            let mut trailer = vec![0; self.sizes.trailer as usize];
            let mut buffers = [
                Buffer::from_slice(SECBUFFER_STREAM_HEADER, &mut header),
                Buffer::from_slice(SECBUFFER_DATA, &mut body),
                Buffer::from_slice(SECBUFFER_STREAM_TRAILER, &mut trailer),
                Buffer::empty(SECBUFFER_EMPTY),
            ];
            let status =
                unsafe { EncryptMessage(&self.context, 0, &mut Descriptor::new(&mut buffers), 0) };
            if status != 0 {
                return Err(status_error("Schannel encrypt", status));
            }
            for buffer in &buffers[..3] {
                if buffer.len != 0 {
                    self.socket
                        .set_write_timeout(Some(self.remaining_timeout()?))?;
                    self.socket.write_all(unsafe { buffer.bytes() })?;
                }
            }
            Ok(len)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.socket.flush()
        }
    }

    impl Drop for SChannel {
        fn drop(&mut self) {
            unsafe {
                if self.context.valid() {
                    DeleteSecurityContext(&self.context);
                }
                if self.credential.valid() {
                    FreeCredentialsHandle(&self.credential);
                }
            }
        }
    }

    fn status_error(action: &str, status: i32) -> io::Error {
        io::Error::other(format!("{action} failed (0x{status:08x})"))
    }

    #[repr(C)]
    struct Handle {
        lo: usize,
        hi: usize,
    }

    impl Handle {
        const INVALID: Self = Self {
            lo: usize::MAX,
            hi: usize::MAX,
        };

        fn valid(&self) -> bool {
            self.lo != usize::MAX && self.hi != usize::MAX
        }
    }

    #[repr(C)]
    struct Buffer {
        len: u32,
        kind: u32,
        data: *mut c_void,
    }

    impl Buffer {
        fn empty(kind: u32) -> Self {
            Self {
                len: 0,
                kind,
                data: null_mut(),
            }
        }

        fn from_slice(kind: u32, bytes: &mut [u8]) -> Self {
            Self {
                len: bytes.len() as u32,
                kind,
                data: bytes.as_mut_ptr().cast(),
            }
        }

        fn kind(&self) -> u32 {
            self.kind & !SECBUFFER_ATTRMASK
        }

        unsafe fn bytes(&self) -> &[u8] {
            std::slice::from_raw_parts(self.data.cast(), self.len as usize)
        }
    }

    struct OwnedToken<'a>(&'a Buffer);

    impl Drop for OwnedToken<'_> {
        fn drop(&mut self) {
            if !self.0.data.is_null() {
                unsafe {
                    FreeContextBuffer(self.0.data);
                }
            }
        }
    }

    #[repr(C)]
    struct Descriptor {
        version: u32,
        count: u32,
        buffers: *mut Buffer,
    }

    impl Descriptor {
        fn new(buffers: &mut [Buffer]) -> Self {
            Self {
                version: 0,
                count: buffers.len() as u32,
                buffers: buffers.as_mut_ptr(),
            }
        }
    }

    #[repr(C)]
    #[derive(Default)]
    struct StreamSizes {
        header: u32,
        trailer: u32,
        max_message: u32,
        buffers: u32,
        block_size: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct TlsParameters {
        alpn_count: u32,
        alpn_ids: *const c_void,
        disabled_protocols: u32,
        disabled_crypto_count: u32,
        disabled_crypto: *const c_void,
        flags: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ModernCredentials {
        version: u32,
        format: u32,
        count: u32,
        certificates: *const c_void,
        root_store: *const c_void,
        mapper_count: u32,
        mappers: *const c_void,
        session_lifespan: u32,
        flags: u32,
        params_count: u32,
        params: *const TlsParameters,
    }

    #[repr(C)]
    #[derive(Default)]
    struct LegacyCredentials {
        version: u32,
        count: u32,
        certificates: *const c_void,
        root_store: *const c_void,
        mapper_count: u32,
        mappers: *const c_void,
        algorithm_count: u32,
        algorithms: *const u32,
        protocols: u32,
        min_cipher_strength: u32,
        max_cipher_strength: u32,
        session_lifespan: u32,
        flags: u32,
        format: u32,
    }

    type KeyCallback =
        unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut *mut c_void, *mut i32);
    #[link(name = "secur32")]
    extern "system" {
        fn AcquireCredentialsHandleW(
            principal: *const u16,
            package: *const u16,
            credential_use: u32,
            logon_id: *const c_void,
            auth_data: *const c_void,
            key_callback: Option<KeyCallback>,
            key_argument: *const c_void,
            credential: *mut Handle,
            expiry: *mut i64,
        ) -> i32;
        fn InitializeSecurityContextW(
            credential: *const Handle,
            context: *const Handle,
            target_name: *const u16,
            requested_attrs: u32,
            reserved1: u32,
            data_representation: u32,
            input: *const Descriptor,
            reserved2: u32,
            new_context: *mut Handle,
            output: *mut Descriptor,
            attrs: *mut u32,
            expiry: *mut i64,
        ) -> i32;
        fn QueryContextAttributesW(context: *const Handle, attr: u32, output: *mut c_void) -> i32;
        fn EncryptMessage(
            context: *const Handle,
            qop: u32,
            buffers: *mut Descriptor,
            sequence: u32,
        ) -> i32;
        fn DecryptMessage(
            context: *const Handle,
            buffers: *mut Descriptor,
            sequence: u32,
            qop: *mut u32,
        ) -> i32;
        fn FreeContextBuffer(buffer: *mut c_void) -> i32;
        fn DeleteSecurityContext(context: *const Handle) -> i32;
        fn FreeCredentialsHandle(credential: *const Handle) -> i32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn login_values_escape_imap_specials_and_reject_command_injection() {
        assert_eq!(
            quote_imap("hello\"\\world").unwrap(),
            "\"hello\\\"\\\\world\""
        );
        assert!(quote_imap("plain\r\nA02 LOGOUT").is_err());
        assert!(quote_imap("x\0y").is_err());
    }

    #[test]
    fn reads_octet_counted_literals_with_tag_like_content() {
        let headers = b"From: Example\r\nSubject: =?UTF-8?B?6aqM6K+B56CB?=\r\n\r\n";
        let body = b"A003 OK\r\nYour verification code is 783482";
        let mut wire = format!(
            "* 1 FETCH (BODY[HEADER.FIELDS (FROM SUBJECT DATE)] {{{}}}\r\n",
            headers.len()
        )
        .into_bytes();
        wire.extend(headers);
        wire.extend(format!(" BODY[TEXT]<0> {{{}}}\r\n", body.len()).as_bytes());
        wire.extend(body);
        wire.extend(b" UID 4)\r\nA003 OK Completed\r\n");
        let parts = read_response(&mut Cursor::new(wire), "A003").unwrap();
        let message = parse_message(7, 4, &parts).unwrap();
        assert_eq!(message.subject, "验证码");
        assert_eq!(message.from, "Example");
        assert_eq!(message.uid_validity, 7);
        assert_eq!(message.uid, 4);
        assert!(message.body.ends_with("Your verification code is 783482"));
    }

    #[test]
    fn decodes_adjacent_utf8_header_words_and_html() {
        assert_eq!(
            decode_header("=?UTF-8?Q?Sign_in?= \t =?UTF-8?B?5Y+35a+G56CB?="),
            "Sign in号密码"
        );
        assert_eq!(
            decode_header("Plain =?UTF-8?Q?hello=ZZ?="),
            "Plain =?UTF-8?Q?hello=ZZ?="
        );
        assert_eq!(
            text_from_html("<p>Your code is <b>123456</b>&nbsp;now.</p><script>secret()</script>"),
            "Your code is 123456 now."
        );
    }

    #[test]
    fn rejects_excessive_literals_and_reports_server_failure_without_echoing_data() {
        assert!(read_response(
            &mut Cursor::new(b"* 3 FETCH (BODY[TEXT] {99999999}\r\n"),
            "A003"
        )
        .is_err());
        let error =
            read_response(&mut Cursor::new(b"A003 NO user-secret\r\n"), "A003").unwrap_err();
        assert!(!error.contains("user-secret"));
    }
}
