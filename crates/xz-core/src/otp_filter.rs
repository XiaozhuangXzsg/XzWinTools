use crate::validate_public_https_url;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoticeKind {
    Otp,
    VerifyLink,
    ChatMessage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoticeSource {
    Qq,
    WeChat,
    Email,
    PhoneSms,
    PhoneLink,
    System,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractedNotice {
    pub kind: NoticeKind,
    pub source: NoticeSource,
    pub sender: String,
    pub body: String,
    pub otp_code: Option<String>,
    pub verify_url: Option<String>,
}

pub fn classify_source(app: &str) -> NoticeSource {
    let app = app.trim().to_ascii_lowercase();
    let has_word = |name| {
        app.split(|c: char| !c.is_alphanumeric())
            .any(|word| word == name)
    };

    if has_word("yourphone")
        || app.contains("yourphonenotifications_")
        || app.contains("phone link")
        || app.contains("phonelink")
        || app.contains("phoneexperiencehost")
        || app.contains("手机连接")
        || app.contains("手機連結")
        || app.contains("手机连结")
    {
        NoticeSource::PhoneLink
    } else if [
        "mail",
        "email",
        "gmail",
        "outlook",
        "thunderbird",
        "webmail",
    ]
    .into_iter()
    .any(has_word)
        || app.contains("outlookforwindows")
        || app.contains("windowscommunicationsapps")
        || app.contains("邮箱")
        || app.contains("郵箱")
    {
        NoticeSource::Email
    } else if has_word("qq")
        || has_word("ntqq")
        || app.contains("tencentqq")
        || app.contains("com.tencent.mobileqq")
    {
        NoticeSource::Qq
    } else if has_word("wechat")
        || has_word("weixin")
        || app.contains("微信")
        || app.contains("tencentwechat")
        || app.contains("com.tencent.mm")
    {
        NoticeSource::WeChat
    } else if has_word("sms")
        || app.contains("短信")
        || app.contains("短訊")
        || app.contains("簡訊")
        || app.contains("microsoft.messaging")
        || ((5..=15).contains(&app.bytes().filter(u8::is_ascii_digit).count())
            && app
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'+' | b' ' | b'-' | b'(' | b')')))
    {
        NoticeSource::PhoneSms
    } else {
        NoticeSource::System
    }
}

pub fn extract_sms_otp(sender: &str, body: &str) -> Option<ExtractedNotice> {
    extract_notice(NoticeSource::PhoneSms, sender, body)
}

pub fn extract_notice(source: NoticeSource, sender: &str, body: &str) -> Option<ExtractedNotice> {
    let body = body.trim();
    if body.is_empty() {
        return None;
    }

    let otp_code = extract_otp_code(body);
    let verify_url = extract_verification_url(body);
    let kind = if otp_code.is_some() {
        NoticeKind::Otp
    } else if verify_url.is_some() {
        NoticeKind::VerifyLink
    } else if matches!(source, NoticeSource::Qq | NoticeSource::WeChat) {
        NoticeKind::ChatMessage
    } else {
        return None;
    };
    Some(ExtractedNotice {
        kind,
        source,
        sender: sender.trim().to_owned(),
        body: body.to_owned(),
        otp_code,
        verify_url,
    })
}

const CODE_MARKERS: &[&str] = &[
    "verification code",
    "authentication code",
    "auth code",
    "confirmation code",
    "security code",
    "login code",
    "log-in code",
    "sign-in code",
    "sign in code",
    "access code",
    "one-time password",
    "one time password",
    "one-time passcode",
    "one time passcode",
    "one-time code",
    "one time code",
    "passcode",
    "otp code",
    "otp",
    "验证码",
    "驗證碼",
    "校验码",
    "校驗碼",
    "安全码",
    "安全碼",
    "动态码",
    "動態碼",
    "动态口令",
    "動態口令",
    "一次性密码",
    "一次性密碼",
    "一次性口令",
    "一次性代码",
    "一次性代碼",
];

const VERIFICATION_TERMS: &[&str] = &[
    "验证",
    "校验",
    "登录",
    "登陆",
    "注册",
    "绑定",
    "修改密码",
    "动态口令",
    "驗證",
    "校驗",
    "登入",
    "註冊",
    "綁定",
    "verify",
    "verification",
    "login",
    "sign in",
    "signin",
    "passcode",
    "one-time",
    "2fa",
    "mfa",
    "confirm",
    "security code",
];

fn verification_context(text: &str) -> bool {
    CODE_MARKERS.iter().chain(VERIFICATION_TERMS).any(|word| {
        text.match_indices(word).any(|(start, _)| {
            starts_with_word(&text[start..], word)
                && (!word.is_ascii()
                    || !text[..start].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
        })
    })
}

fn mask_urls(text: &str) -> String {
    // Keep byte offsets intact for candidate slices into the original text.
    let mut bytes = text.as_bytes().to_vec();
    for (start, _) in text.match_indices("://").chain(text.match_indices("www.")) {
        let from = start
            - text[..start]
                .bytes()
                .rev()
                .take_while(u8::is_ascii_alphanumeric)
                .count();
        let to = text[start..]
            .find(|c: char| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(
                        c,
                        '<' | '>'
                            | '"'
                            | '\''
                            | '('
                            | ')'
                            | '['
                            | ']'
                            | '。'
                            | '，'
                            | '、'
                            | '；'
                            | '！'
                            | '？'
                            | '（'
                            | '）'
                            | '【'
                            | '】'
                    )
            })
            .map_or(text.len(), |i| start + i);
        bytes[from..to].fill(b' ');
    }
    String::from_utf8(bytes).expect("URL masking preserves UTF-8")
}

fn extract_otp_code(body: &str) -> Option<String> {
    let mut normalized = String::with_capacity(body.len());
    for c in body.chars() {
        let c = match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '\u{2010}'..='\u{2015}' => '-',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        normalized.push(c);
    }
    let lowercase = normalized.to_ascii_lowercase();
    let masked = mask_urls(&lowercase);
    let has_context = verification_context(&masked);
    let is_code_char = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let mut start = 0;
    let mut best = None;
    for part in masked.split_inclusive(|c| !is_code_char(c)) {
        let token = part.trim_end_matches(|c| !is_code_char(c));
        let token_start = start;
        start += part.len();
        let mut end = token_start + token.len();
        if token.len() == 3
            && token.bytes().all(|c| c.is_ascii_digit())
            && masked.as_bytes().get(end) == Some(&b' ')
            && masked
                .as_bytes()
                .get(end + 1..end + 4)
                .is_some_and(|digits| digits.iter().all(u8::is_ascii_digit))
            && !masked
                .as_bytes()
                .get(end + 4)
                .is_some_and(u8::is_ascii_alphanumeric)
        {
            end += 4;
        }
        if !(4..=9).contains(&(end - token_start)) {
            continue;
        }
        let before = &masked[..token_start];
        let after = &masked[end..];
        let code = normalized[token_start..end].replace(' ', "");
        let tight_before = marker_before(before);
        let tight = tight_before
            || marker_after(after)
            || (ends_with_word(before.trim_end(), "code")
                && starts_with_word(after.trim_start(), "to verify"));
        let digits = code.bytes().filter(u8::is_ascii_digit).count();
        if !valid_code(&code)
            || !(tight || has_context && digits > 0)
            || part_of_number_or_identifier(&normalized[..token_start], &lowercase[end..], &code)
            || unrelated_label(before, tight_before)
        {
            continue;
        }
        let score = (tight, digits == 6 || digits < code.len());
        if best.as_ref().is_none_or(|(rank, _)| score > *rank) {
            best = Some((score, code));
        }
    }
    best.map(|(_, code)| code)
}

fn unrelated_label(before: &str, tight: bool) -> bool {
    if tight {
        return false;
    }
    let clause = before
        .rsplit(['.', ';', '!', '?', '。', '；', ',', '，'])
        .next()
        .unwrap_or(before);
    let start = clause.char_indices().rev().nth(47).map_or(0, |(i, _)| i);
    let clause = &clause[start..];
    [
        "order",
        "purchase",
        "tracking",
        "package",
        "parcel",
        "shipment",
        "booking",
        "phone number",
        "sent to",
        "invoice",
        "price",
        "amount",
        "total",
        "订单",
        "单号",
        "快递",
        "运单",
        "手机号",
        "发送至",
        "金额",
        "价格",
    ]
    .iter()
    .any(|word| clause.contains(word))
}

fn valid_code(token: &str) -> bool {
    let digits = token.bytes().filter(u8::is_ascii_digit).count();
    let letters = token.bytes().filter(u8::is_ascii_alphabetic).count();
    let alphanumeric = digits + letters;
    let separator = token.len() - alphanumeric;
    token
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && (4..=8).contains(&alphanumeric)
        && (separator == 0
            || (separator == 1
                && digits > 0
                && letters > 0
                && !token.starts_with('-')
                && !token.ends_with('-')))
        && (digits > 0
            || (token.bytes().all(|c| c.is_ascii_uppercase())
                && !matches!(
                    token,
                    "CODE"
                        | "ENTER"
                        | "EXPIRED"
                        | "ORDER"
                        | "PLEASE"
                        | "REQUIRED"
                        | "REQUEST"
                        | "SENT"
                        | "TRACKING"
                        | "YOUR"
                )))
        && !token
            .parse::<u16>()
            .is_ok_and(|number| token.len() == 4 && (1990..=2099).contains(&number))
        && !token.parse::<u32>().is_ok_and(|number| {
            token.len() == 8
                && (1990..=2099).contains(&(number / 10_000))
                && (1..=12).contains(&(number / 100 % 100))
                && (1..=31).contains(&(number % 100))
        })
}

fn part_of_number_or_identifier(before: &str, after: &str, token: &str) -> bool {
    let touches = |punct: char, word: Option<char>| {
        matches!(punct, '-' | '.' | '/' | '_' | '@' | '\\' | '%')
            && word.is_some_and(|c| c.is_ascii_alphanumeric())
    };
    let mut left = before.chars().rev();
    let mut right = after.chars();
    if left.next().is_some_and(|c| touches(c, left.next()))
        || right.next().is_some_and(|c| touches(c, right.next()))
    {
        return true;
    }

    if token.bytes().all(|c| c.is_ascii_digit()) {
        let numeric_separator = |punct, neighbor: Option<char>| {
            matches!(punct, ':' | ',') && neighbor.is_some_and(|c| c.is_ascii_digit())
        };
        let mut left = before.chars().rev();
        let mut right = after.chars();
        if left
            .next()
            .is_some_and(|c| numeric_separator(c, left.next()))
            || right
                .next()
                .is_some_and(|c| numeric_separator(c, right.next()))
        {
            return true;
        }
    }
    let before = before.trim_end();
    let after = after.trim_start();
    before.ends_with(['¥', '￥', '$', '€', '£', '+'])
        || (token.bytes().all(|c| c.is_ascii_digit())
            && (after.starts_with(['元', '円', '块', '塊', '$', '¥', '年', '月', '日'])
                || after
                    .trim_start_matches([' ', '.', '(', ')'])
                    .starts_with(|c: char| c.is_ascii_digit())
                || before
                    .trim_end_matches([' ', '.', '(', ')'])
                    .ends_with(|c: char| c.is_ascii_digit())
                || ["rmb", "cny", "usd", "eur", "dollars", "yuan"]
                    .iter()
                    .any(|word| starts_with_word(after, word))))
}

fn marker_before(text: &str) -> bool {
    let start = text.char_indices().rev().nth(127).map_or(0, |(i, _)| i);
    let text = &text[start..];
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = collapsed.as_str();
    let text = text.trim_end_matches([' ', ':', '=', '(', '[', '【', '「', '“', '\'', '"', '#']);
    let marker_end = ["is", "为", "為", "是"]
        .iter()
        .find_map(|connector| strip_word_suffix(text, connector))
        .map_or(text, str::trim_end);
    CODE_MARKERS.iter().any(|marker| {
        strip_word_suffix(marker_end, marker).is_some_and(|before| {
            // A code label can occur in a URL, or describe a parcel/order identifier.
            let last = before.rsplit(' ').next().unwrap_or_default();
            !last.contains("://")
                && !last.starts_with("www.")
                && ![
                    "order", "purchase", "tracking", "package", "parcel", "shipment", "booking",
                ]
                .iter()
                .any(|context| strip_word_suffix(before.trim_end(), context).is_some())
        })
    })
}

fn marker_after(text: &str) -> bool {
    let text = text.trim_start_matches([' ', ')', ']', '】', '」', '”', '\'', '"']);
    let text = [
        "is your ",
        "is the ",
        "is ",
        "as your ",
        "as the ",
        "为您的",
        "為您的",
        "是您的",
    ]
    .iter()
    .find_map(|prefix| text.strip_prefix(prefix));
    text.is_some_and(|rest| {
        CODE_MARKERS
            .iter()
            .any(|marker| starts_with_word(rest, marker))
    })
}

fn starts_with_word(text: &str, word: &str) -> bool {
    text.strip_prefix(word).is_some_and(|rest| {
        !word.is_ascii() || !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn ends_with_word(text: &str, word: &str) -> bool {
    strip_word_suffix(text, word).is_some()
}

fn strip_word_suffix<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    text.strip_suffix(word).filter(|rest| {
        !word.is_ascii() || !rest.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn extract_verification_url(body: &str) -> Option<String> {
    let lowercase = body.to_ascii_lowercase();
    let context = verification_context(&mask_urls(&lowercase));
    let mut fallback = None;
    let matched = lowercase.match_indices("https://").find_map(|(start, _)| {
        let prefix = &body[..start];
        if prefix.ends_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '=' | '/' | '_'))
            || prefix.strip_suffix(':').is_some_and(|before| {
                let label = before.rsplit(|c: char| !c.is_ascii_alphanumeric()).next();
                !label.is_some_and(|label| {
                    ["", "verify", "login", "confirm", "open", "url", "link"]
                        .iter()
                        .any(|word| label.eq_ignore_ascii_case(word))
                })
            })
        {
            return None;
        }
        let rest = &body[start + "https://".len()..];
        let end = rest
            .find(|c: char| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(
                        c,
                        '<' | '>'
                            | '"'
                            | '\''
                            | '“'
                            | '”'
                            | '。'
                            | '，'
                            | '！'
                            | '；'
                            | '）'
                            | '】'
                    )
            })
            .unwrap_or(rest.len());
        let location = rest[..end].trim_end_matches(['.', ',', ';', '!', ')', ']']);
        let url = format!("https://{}", location.replace("&amp;", "&"));
        let url = validate_public_https_url(&url).ok()?;
        if verification_route(&url["https://".len()..]) {
            return Some(url);
        }
        if context && fallback.is_none() {
            fallback = Some(url);
        }
        None
    });
    matched.or(fallback)
}

fn verification_route(location: &str) -> bool {
    let (_, route) = location.split_at(location.find(['/', '?', '#']).unwrap_or(location.len()));
    let route = route.to_ascii_lowercase();
    let (path, query) = route.split_once('?').unwrap_or((&route, ""));
    let token_query = query.split('&').any(|parameter| {
        parameter.split_once('=').is_some_and(|(key, value)| {
            !value.is_empty()
                && matches!(
                    key,
                    "token"
                        | "verify_token"
                        | "verification_token"
                        | "auth_token"
                        | "activation_token"
                        | "confirmation_token"
                )
        })
    });
    if token_query {
        return true;
    }

    let mut segments = path.split(['/', '#']).filter(|segment| !segment.is_empty());
    let Some(first) = segments.next() else {
        return false;
    };
    if matches!(
        first,
        "news" | "blog" | "articles" | "help" | "docs" | "static" | "assets"
    ) {
        return false;
    }
    std::iter::once(first).chain(segments).any(|segment| {
        let (stem, _) = segment.split_once('.').unwrap_or((segment, ""));
        matches!(
            stem,
            "verify"
                | "verification"
                | "verify-email"
                | "verify_email"
                | "login"
                | "log-in"
                | "signin"
                | "sign-in"
                | "confirm"
                | "confirmation"
                | "confirm-email"
                | "confirm_email"
                | "auth"
                | "authenticate"
                | "authentication"
                | "oauth"
                | "oauth2"
                | "token"
                | "activate"
                | "activation"
                | "reset-password"
                | "reset_password"
                | "magic"
                | "magic-link"
                | "validate"
                | "check"
                | "callback"
                | "sso"
                | "redeem"
                | "email-confirm"
                | "verify-account"
                | "confirm-account"
                | "click"
                | "c"
                | "v"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_english_and_chinese_codes() {
        let examples = [
            ("Your verification code is 483625.", "483625"),
            ("Use verification code: 6549.", "6549"),
            ("OTP: AbC123", "AbC123"),
            ("OTP: ZKSP", "ZKSP"),
            ("Your SECURITY CODE is AB-12CD.", "AB-12CD"),
            ("OTP code: 56219", "56219"),
            ("Auth code: 841715", "841715"),
            ("Verification   code: 7524", "7524"),
            ("One-time password: 94851476", "94851476"),
            ("One time code: 65798", "65798"),
            ("Security code (908764).", "908764"),
            ("Your login code is 345667.", "345667"),
            ("You can use 8475 as your verification code.", "8475"),
            ("552213 is your authentication code.", "552213"),
            ("Passcode: [7821]", "7821"),
            ("【登录提醒】您的验证码为：318499，请勿泄露。", "318499"),
            ("您的驗證碼是 ７６２４９８，請勿轉發。", "762498"),
            ("登入驗證碼：F9A68。", "F9A68"),
            ("885297 为您的验证码。", "885297"),
            ("短信校验码【912405】", "912405"),
            ("一次性密碼： 67351234", "67351234"),
            ("验证码是 892321，有效期 10 分钟。", "892321"),
            ("Order ID: 9324; verification code: 536749", "536749"),
            ("Please use code 13375 to verify your account.", "13375"),
            ("OTP: A7K-92M", "A7K-92M"),
            ("OTP: G-426815", "G-426815"),
            ("OTP: AB12-CD34", "AB12-CD34"),
            ("OTP: 426 815", "426815"),
            (
                "【某平台】482910（登录验证码，5分钟内有效，请勿泄露）",
                "482910",
            ),
            (
                "X9B2C4. Enter this on the page to complete sign in.",
                "X9B2C4",
            ),
            (
                "You requested verification. Enter 9a3F7k on the next screen.",
                "9a3F7k",
            ),
            (
                "Sign in using the value on the next line.\n2026AB",
                "2026AB",
            ),
            ("A7K92M is visible, but your OTP is 1234.", "1234"),
        ];
        for (body, code) in examples {
            let notice = extract_sms_otp("Example", body).unwrap_or_else(|| panic!("{body}"));
            assert_eq!(notice.kind, NoticeKind::Otp, "{body}");
            assert_eq!(notice.source, NoticeSource::PhoneSms, "{body}");
            assert_eq!(notice.otp_code.as_deref(), Some(code), "{body}");
        }
    }

    #[test]
    fn rejects_numbers_and_prose_outside_code_context() {
        let examples = [
            "Call 12345678 today",
            "Your order number is 762498",
            "快递单号 731902，取件码 6185",
            "Verification code sent to 13800138000",
            "验证码已发送至 13800138000",
            "Your verification code is +1-212-555-0181",
            "Your verification code is 1234-5678",
            "Your verification code is (1234) 5678",
            "Verification code: 13800138000",
            "Order confirmation code: 4X901K",
            "Package access code: 163947",
            "OTP: 2026",
            "验证码：1990",
            "验证码：2099",
            "验证码：¥1234",
            "OTP: $5634",
            "Verification code: 5621.67",
            "您的验证码 5124 元",
            "Confirmation code: 9843 USD",
            "验证码是 123",
            "Verification code: 123456789",
            "Please enter your verification code from the other device.",
            "OTP: unavailable",
            "OTP: sent",
            "OTP: SENT TO YOUR EMAIL",
            "STOP 4821",
            "Product code 8423",
            "Discount code 8423",
            "A verification code is required. Tracking number is 9156.",
            "Your security code email was sent to john2025@example.com.",
            "https://example.com/news/verification-code-562194",
            "https://example.com/otp:123456",
            "https://example.com/#otp:123456",
            "http://example.com/verify?token=2345",
            "Login notice. Your payment total is 426815.",
            "登录提醒。订单号为 XR4268。",
            "Login scheduled for 20261208 at 12:3456.",
            "Verify your account. Receipt: 1,2345.",
            "Learn at https://example.com/文档/OTP:123456",
        ];
        for body in examples {
            assert!(extract_sms_otp("Example", body).is_none(), "{body}");
        }
    }

    #[test]
    fn selects_public_verification_urls_only() {
        let examples = [
            (
                "Verify now: <https://example.com/verification?t=abc>.",
                Some("https://example.com/verification?t=abc"),
            ),
            (
                "登入連結：https://example.com/auth/callback?key=ab-12。",
                Some("https://example.com/auth/callback?key=ab-12"),
            ),
            (
                "Open (https://example.com/session?token=abc).",
                Some("https://example.com/session?token=abc"),
            ),
            (
                "https://example.com/activate?x=abc&amp;t=123",
                Some("https://example.com/activate?x=abc&t=123"),
            ),
            (
                "https://auth.example.com/confirm",
                Some("https://auth.example.com/confirm"),
            ),
            (
                "https://example.com/login",
                Some("https://example.com/login"),
            ),
            (
                "Verify:https://example.com/verify_email",
                Some("https://example.com/verify_email"),
            ),
            ("https://example.com/news/verification-code-562194", None),
            ("https://auth.example.com/static/favicon.ico", None),
            ("https://example.com/static?article=login", None),
            ("https://192.168.2.1/activate", None),
            ("https://0x7f.0.0.1/confirm", None),
            ("https://127.0.0.1/verify", None),
            ("https://host.local/verify", None),
            ("https://example.com@evil.example/verify", None),
            ("javascript:https://example.com/verify", None),
            ("Read more at https://example.com/products/452615", None),
            (
                "Sign in using this link: https://go.example/ER7x",
                Some("https://go.example/ER7x"),
            ),
            (
                "Activate: https://example.com/redeem/K3",
                Some("https://example.com/redeem/K3"),
            ),
            ("Verification: https://192.168.1.1/go", None),
        ];
        for (body, expected) in examples {
            assert_eq!(
                extract_verification_url(body).as_deref(),
                expected,
                "{body}"
            );
        }
        let notice =
            extract_sms_otp("Example", "OTP: 714509 or https://example.com/verify").unwrap();
        assert_eq!(notice.kind, NoticeKind::Otp);
        assert!(notice.verify_url.is_some());
    }

    #[test]
    fn wechat_package_preserves_phone_link_envelope() {
        assert_eq!(classify_source("com.tencent.mm"), NoticeSource::WeChat);
        assert_eq!(
            classify_source("YourPhoneNotifications_com.tencent.mm"),
            NoticeSource::PhoneLink
        );
    }

    #[test]
    fn keeps_recognized_chats_and_classifies_windows_sources() {
        let examples = [
            ("Tencent.QQ_123", NoticeSource::Qq),
            ("NTQQ.exe", NoticeSource::Qq),
            ("com.tencent.mobileqq", NoticeSource::Qq),
            ("QQ", NoticeSource::Qq),
            ("Tencent.WeChat", NoticeSource::WeChat),
            ("微信", NoticeSource::WeChat),
            ("Weixin.exe", NoticeSource::WeChat),
            ("Microsoft.YourPhone_8wekyb3d8bbwe", NoticeSource::PhoneLink),
            ("Phone Link", NoticeSource::PhoneLink),
            ("手机连接", NoticeSource::PhoneLink),
            ("Microsoft.OutlookForWindows_8weky", NoticeSource::Email),
            ("Mozilla Thunderbird", NoticeSource::Email),
            (
                "microsoft.windowscommunicationsapps_8weky",
                NoticeSource::Email,
            ),
            (
                "Google Chrome • alice@example.com - Gmail",
                NoticeSource::Email,
            ),
            ("mail.google.com - Microsoft Edge", NoticeSource::Email),
            ("mail.qq.com - Microsoft Edge", NoticeSource::Email),
            ("QQ 邮箱", NoticeSource::Email),
            ("QQ音乐", NoticeSource::System),
            ("SMS", NoticeSource::PhoneSms),
            ("+1 (555) 010-1134", NoticeSource::PhoneSms),
            ("106980095566", NoticeSource::PhoneSms),
            ("Windows Update", NoticeSource::System),
            ("IraqQuest", NoticeSource::System),
        ];
        for (app, source) in examples {
            assert_eq!(classify_source(app), source, "{app}");
        }
        let notice = extract_notice(NoticeSource::WeChat, "Lin", "今晚见").unwrap();
        assert_eq!(notice.kind, NoticeKind::ChatMessage);
        assert_eq!(notice.sender, "Lin");
        assert_eq!(notice.body, "今晚见");
        assert!(extract_notice(NoticeSource::Qq, "Lin", " ").is_none());
        assert!(extract_sms_otp("Lin", "今晚见").is_none());
    }
}
