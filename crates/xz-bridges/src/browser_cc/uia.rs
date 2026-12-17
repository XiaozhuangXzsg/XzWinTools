//! UI Automation for visible browser documents and Windows Live Captions.
//! These vtable prefixes follow the Windows SDK UIAutomationClient.idl since
//! the workspace's windows crate does not enable the Accessibility feature.

use std::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr,
    time::{Duration, Instant},
};
use windows::{
    core::{IUnknown, IUnknown_Vtbl, Interface, BSTR, GUID, HRESULT, VARIANT},
    Win32::{
        Foundation::{HWND, RECT},
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};

type Raw = *mut c_void;
type Out = *mut Raw;
type Find = unsafe extern "system" fn(Raw, i32, Raw, Out) -> HRESULT;

const CUI_AUTOMATION: GUID = GUID::from_u128(0xff48dba4_60ef_4201_aa87_54103eef594e);
const SUBTREE: i32 = 7;
const DESCENDANTS: i32 = 4;
const CONTROL_TYPE: i32 = 30003;
const AUTOMATION_ID: i32 = 30011;
const CLASS_NAME: i32 = 30012;
const IS_OFFSCREEN: i32 = 30022;
const DOCUMENT: i32 = 50030;
const TEXT: i32 = 50020;
const MATCH_SUBSTRING: i32 = 2;

macro_rules! com_interface {
    ($name:ident, $vtable:ty, $iid:literal) => {
        #[repr(transparent)]
        #[derive(Clone)]
        struct $name(IUnknown);
        // Each wrapper has the same layout and reference ownership as IUnknown.
        unsafe impl Interface for $name {
            type Vtable = $vtable;
            const IID: GUID = GUID::from_u128($iid);
        }
    };
}

com_interface!(
    IUIAutomation,
    AutomationVtable,
    0x30cbe57d_d9d0_452a_ab13_7ac5ac4825ee
);
com_interface!(
    IUIAutomation2,
    Automation2Vtable,
    0x34723aff_0c9d_49d0_9896_7ab52df8cd8a
);
com_interface!(
    IUIAutomationElement,
    ElementVtable,
    0xd22108aa_8ac5_49a5_837b_37bbb3d7591e
);
com_interface!(
    IUIAutomationElementArray,
    ElementArrayVtable,
    0x14314595_b4bc_4055_95f2_58f2e42c9855
);

#[repr(C)]
pub struct AutomationVtable {
    base: IUnknown_Vtbl,
    compare_elements_to_get_root: [usize; 3],
    element_from_handle: unsafe extern "system" fn(Raw, HWND, Out) -> HRESULT,
    element_from_point_to_create_false_condition: [usize; 16],
    create_property_condition:
        unsafe extern "system" fn(Raw, i32, MaybeUninit<VARIANT>, Out) -> HRESULT,
    create_property_condition_ex:
        unsafe extern "system" fn(Raw, i32, MaybeUninit<VARIANT>, i32, Out) -> HRESULT,
    create_and_condition: unsafe extern "system" fn(Raw, Raw, Raw, Out) -> HRESULT,
    and_array: [usize; 2],
    create_or_condition: unsafe extern "system" fn(Raw, Raw, Raw, Out) -> HRESULT,
}

#[repr(C)]
pub struct Automation2Vtable {
    base: AutomationVtable,
    or_array_to_connection_timeout: [usize; 32],
    set_connection_timeout: unsafe extern "system" fn(Raw, u32) -> HRESULT,
    transaction_timeout: usize,
    set_transaction_timeout: unsafe extern "system" fn(Raw, u32) -> HRESULT,
}

#[repr(C)]
pub struct ElementVtable {
    base: IUnknown_Vtbl,
    set_focus_and_get_runtime_id: [usize; 2],
    find_first: Find,
    find_all: Find,
    find_first_build_cache_to_current_localized_control_type: [usize; 16],
    current_name: unsafe extern "system" fn(Raw, *mut MaybeUninit<BSTR>) -> HRESULT,
    current_accelerator_key_to_current_item_status: [usize; 19],
    current_bounding_rectangle: unsafe extern "system" fn(Raw, *mut RECT) -> HRESULT,
}

#[repr(C)]
pub struct ElementArrayVtable {
    base: IUnknown_Vtbl,
    length: unsafe extern "system" fn(Raw, *mut i32) -> HRESULT,
    get_element: unsafe extern "system" fn(Raw, i32, Out) -> HRESULT,
}

fn interface_out<T: Interface>(call: impl FnOnce(Out) -> HRESULT) -> Option<T> {
    let mut raw = ptr::null_mut();
    call(&mut raw).ok().ok()?;
    // On success COM returns an owned interface reference, or null for no match.
    (!raw.is_null()).then(|| unsafe { T::from_raw(raw) })
}

fn find_first(
    element: &IUIAutomationElement,
    scope: i32,
    condition: &IUnknown,
) -> Option<IUIAutomationElement> {
    interface_out(|out| unsafe {
        (element.vtable().find_first)(element.as_raw(), scope, condition.as_raw(), out)
    })
}

fn bounds(element: &IUIAutomationElement) -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe { (element.vtable().current_bounding_rectangle)(element.as_raw(), &mut rect) }
        .ok()
        .ok()?;
    (rect.left < rect.right && rect.top < rect.bottom).then_some(rect)
}

pub(super) struct Automation {
    api: IUIAutomation,
    document: IUnknown,
    visible_text: IUnknown,
    youtube_captions: IUnknown,
    bilibili_captions: IUnknown,
    youtube_player: IUnknown,
    bilibili_player: IUnknown,
}

fn condition(api: &IUIAutomation, property: i32, value: VARIANT) -> Option<IUnknown> {
    interface_out(|out| unsafe {
        (api.vtable().create_property_condition)(
            api.as_raw(),
            property,
            std::mem::transmute_copy(&value),
            out,
        )
    })
}

fn text_condition(api: &IUIAutomation, property: i32, value: &str) -> Option<IUnknown> {
    let value = VARIANT::from(BSTR::from(value));
    interface_out(|out| unsafe {
        (api.vtable().create_property_condition_ex)(
            api.as_raw(),
            property,
            std::mem::transmute_copy(&value),
            MATCH_SUBSTRING,
            out,
        )
    })
}

fn combine(
    api: &IUIAutomation,
    method: unsafe extern "system" fn(Raw, Raw, Raw, Out) -> HRESULT,
    left: &IUnknown,
    right: &IUnknown,
) -> Option<IUnknown> {
    interface_out(|out| unsafe { method(api.as_raw(), left.as_raw(), right.as_raw(), out) })
}

fn region(api: &IUIAutomation, class: &str, id: &str) -> Option<IUnknown> {
    let class = text_condition(api, CLASS_NAME, class)?;
    let id = text_condition(api, AUTOMATION_ID, id)?;
    combine(api, api.vtable().create_or_condition, &class, &id)
}

fn caption_regions(api: &IUIAutomation, names: &[&str]) -> Option<IUnknown> {
    let mut result = region(api, names.first()?, names.first()?)?;
    for name in &names[1..] {
        result = combine(
            api,
            api.vtable().create_or_condition,
            &result,
            &region(api, name, name)?,
        )?;
    }
    Some(result)
}

#[derive(Clone, Copy)]
enum Scope {
    Container,
    Player(RECT),
    Document(RECT),
    Live,
}

impl Automation {
    pub(super) fn new() -> Option<Self> {
        let api: IUIAutomation =
            unsafe { CoCreateInstance(&CUI_AUTOMATION, None, CLSCTX_INPROC_SERVER) }.ok()?;
        if let Ok(api2) = api.cast::<IUIAutomation2>() {
            unsafe {
                let _ = (api2.vtable().set_connection_timeout)(api2.as_raw(), 160);
                let _ = (api2.vtable().set_transaction_timeout)(api2.as_raw(), 160);
            }
        }
        let doc = condition(&api, CONTROL_TYPE, DOCUMENT.into())?;
        let onscreen = condition(&api, IS_OFFSCREEN, false.into())?;
        let document = combine(&api, api.vtable().create_and_condition, &doc, &onscreen)?;
        let text = condition(&api, CONTROL_TYPE, TEXT.into())?;
        let visible_text = combine(&api, api.vtable().create_and_condition, &text, &onscreen)?;
        Some(Self {
            document,
            visible_text,
            youtube_captions: caption_regions(
                &api,
                &[
                    "caption-window",
                    "ytp-caption-window",
                    "caption-visual-line",
                ],
            )?,
            bilibili_captions: caption_regions(
                &api,
                &[
                    "subtitle-panel",
                    "bpx-player-subtitle",
                    "bilibili-player-video-subtitle",
                ],
            )?,
            youtube_player: region(&api, "html5-video-player", "movie_player")?,
            bilibili_player: region(&api, "bpx-player-video-area", "bilibili-player")?,
            api,
        })
    }

    pub(super) fn captions(&self, hwnd: HWND, source: &str) -> Option<(String, String)> {
        let root: IUIAutomationElement = interface_out(|out| unsafe {
            (self.api.vtable().element_from_handle)(self.api.as_raw(), hwnd, out)
        })?;
        let document = find_first(&root, SUBTREE, &self.document)?;
        let (captions, player) = if source == "YouTube" {
            (&self.youtube_captions, &self.youtube_player)
        } else {
            (&self.bilibili_captions, &self.bilibili_player)
        };
        if let Some(scope) = find_first(&document, DESCENDANTS, captions) {
            if let Some(lines) = self.lines(&scope, Scope::Container) {
                return Some(lines);
            }
        }
        if let Some(player) = find_first(&document, DESCENDANTS, player) {
            if let Some(rect) = bounds(&player) {
                return self.lines(&player, Scope::Player(rect));
            }
        }
        // Chromium may expose neither CSS classes nor player automation IDs.
        self.lines(&document, Scope::Document(bounds(&document)?))
    }

    pub(super) fn live_captions(&self, hwnd: HWND) -> Option<(String, String)> {
        let root: IUIAutomationElement = interface_out(|out| unsafe {
            (self.api.vtable().element_from_handle)(self.api.as_raw(), hwnd, out)
        })?;
        self.lines(&root, Scope::Live)
    }

    fn lines(&self, scope: &IUIAutomationElement, mode: Scope) -> Option<(String, String)> {
        let start = Instant::now();
        let results: IUIAutomationElementArray = interface_out(|out| unsafe {
            (scope.vtable().find_all)(scope.as_raw(), SUBTREE, self.visible_text.as_raw(), out)
        })?;
        let mut len = 0;
        unsafe { (results.vtable().length)(results.as_raw(), &mut len) }
            .ok()
            .ok()?;
        let mut captions = Vec::new();
        let first = if matches!(mode, Scope::Live) {
            len.saturating_sub(32).max(0)
        } else {
            0
        };
        for index in first..len.min(first + 32) {
            if start.elapsed() >= Duration::from_millis(160) {
                break;
            }
            let Some(element): Option<IUIAutomationElement> = interface_out(|out| unsafe {
                (results.vtable().get_element)(results.as_raw(), index, out)
            }) else {
                continue;
            };
            let Some(rect) = bounds(&element) else {
                continue;
            };
            let inside = match mode {
                Scope::Player(player) => in_caption_band(rect, player, false),
                Scope::Document(doc) => in_caption_band(rect, doc, true),
                _ => true,
            };
            if !inside {
                continue;
            }
            let mut name = MaybeUninit::new(BSTR::new());
            if unsafe { (element.vtable().current_name)(element.as_raw(), &mut name) }.is_err() {
                continue;
            }
            let name = unsafe { name.assume_init() }.to_string();
            if matches!(mode, Scope::Live) {
                captions.push((rect.top, rect.left, name));
                continue;
            }
            let text = name.split_whitespace().collect::<Vec<_>>().join(" ");
            if caption_text(&text) && !captions.iter().any(|(_, _, old)| old == &text) {
                captions.push((rect.top, rect.left, text));
            }
        }
        captions.sort_by_key(|&(top, left, _)| (top, left));
        let mut lines = captions.into_iter().map(|(_, _, text)| text);
        if matches!(mode, Scope::Live) {
            return live_lines(&lines.collect::<Vec<_>>().join("\n"));
        }
        Some((lines.next()?, lines.next().unwrap_or_default()))
    }
}

fn live_lines(text: &str) -> Option<(String, String)> {
    let mut lines = text.lines().rev().map(str::trim).filter(|line| {
        !line.is_empty()
            && line.chars().count() <= 2048
            && !matches!(
                line.trim_end_matches(['.', '…', '。'])
                    .to_ascii_lowercase()
                    .as_str(),
                "live captions"
                    | "实时字幕"
                    | "ready to caption"
                    | "正在准备实时字幕"
                    | "ready to caption in english"
                    | "准备就绪"
                    | "settings"
                    | "设置"
                    | "listening"
                    | "正在聆听"
            )
    });
    let latest = lines.next()?;
    Some(match lines.find(|line| *line != latest) {
        Some(previous) => (previous.into(), latest.into()),
        None => (latest.into(), String::new()),
    })
}

fn in_caption_band(rect: RECT, player: RECT, relaxed: bool) -> bool {
    let width = i64::from(player.right) - i64::from(player.left);
    let height = i64::from(player.bottom) - i64::from(player.top);
    let center = (i64::from(rect.left) + i64::from(rect.right)) / 2 - i64::from(player.left);
    let top = i64::from(rect.top) - i64::from(player.top);
    let bottom = i64::from(rect.bottom) - i64::from(player.top);
    if relaxed {
        return (width / 5..=width * 4 / 5).contains(&center)
            && (height / 2..=height * 97 / 100).contains(&top)
            && bottom <= height;
    }
    (width / 4..=width * 3 / 4).contains(&center)
        && (height * 3 / 5..=height * 19 / 20).contains(&top)
        && bottom <= height
}

fn caption_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let compact = lower.split_whitespace().collect::<String>();
    if compact
        .strip_suffix(['x', '×'])
        .is_some_and(|speed| speed.parse::<f32>().is_ok())
        || compact
            .strip_suffix('p')
            .is_some_and(|quality| quality.parse::<u32>().is_ok())
        || matches!(
            compact.as_str(),
            "4k" | "8k" | "2k" | "hdr" | "hd" | "sd" | "uhd" | "4khdr"
        )
        || (compact.contains(':')
            && compact
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, ':' | '/' | '-' | '.')))
    {
        return false;
    }
    (1..=400).contains(&text.chars().count())
        && text.chars().any(char::is_alphabetic)
        && !matches!(
            lower.as_str(),
            "youtube"
                | "bilibili"
                | "哔哩哔哩"
                | "play"
                | "pause"
                | "settings"
                | "subtitles/closed captions"
                | "cc"
                | "subtitles"
                | "closed captions"
                | "full screen"
                | "fullscreen"
                | "volume"
                | "mute"
                | "播放"
                | "暂停"
                | "设置"
                | "字幕"
                | "弹幕"
                | "高清"
                | "全屏"
                | "静音"
                | "音量"
                | "倍速"
                | "清晰度"
                | "自动"
                | "网页全屏"
                | "宽屏模式"
                | "画中画"
                | "发个弹幕见证当下"
                | "发送"
                | "收藏"
                | "点赞"
                | "投币"
                | "分享"
                | "关注"
                | "订阅"
                | "评论"
                | "subscribe"
                | "share"
                | "like"
                | "dislike"
                | "comments"
                | "save"
                | "autoplay"
                | "next"
                | "quality"
                | "playback speed"
                | "theater mode"
                | "miniplayer"
                | "unmute"
                | "watch later"
                | "show more"
                | "more videos"
        )
        && ![
            "play (",
            "pause (",
            "settings (",
            "skip ad",
            "跳过广告",
            "mute (",
            "unmute (",
            "full screen (",
            "subtitles/closed captions (",
            "next (",
            "播放 (",
            "暂停 (",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_browser_controls_and_timestamps() {
        for label in [
            "字幕",
            "0:21 / 1:33",
            "Fullscreen",
            "Skip ad in 2",
            "01:23 / 12:34",
            "12:34",
            "1:02:03",
            "1.0x",
            "1.5x",
            "2.0x",
            "1080P",
            "720P",
            "4K",
            "HDR",
            "倍速",
            "Playback speed",
        ] {
            assert!(!caption_text(label));
        }
        assert!(caption_text("我们继续看这个例子。"));
    }

    #[test]
    fn live_caption_lines_skip_status_and_keep_latest_pair() {
        assert_eq!(
            live_lines("Live captions\n实时字幕\nReady to caption.\n正在准备实时字幕…"),
            None
        );
        assert_eq!(
            live_lines("previous\r\n first \n\nsecond\nSettings"),
            Some(("first".into(), "second".into()))
        );
        assert_eq!(
            live_lines("实时字幕\n你好\n你好\n"),
            Some(("你好".into(), String::new()))
        );
        assert!(caption_text("Meet me at 12:34"));
    }

    #[test]
    fn timeout_method_slots_match_uia2() {
        let slot = std::mem::size_of::<usize>();
        assert_eq!(
            std::mem::offset_of!(Automation2Vtable, set_connection_timeout),
            61 * slot
        );
        assert_eq!(
            std::mem::offset_of!(Automation2Vtable, set_transaction_timeout),
            63 * slot
        );
    }

    #[test]
    fn native_uia_initializes_caption_conditions() {
        let _apartment = crate::Apartment::enter().unwrap();
        assert!(Automation::new().is_some());
    }
}
