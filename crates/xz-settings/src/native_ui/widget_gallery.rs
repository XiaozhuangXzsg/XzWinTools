use std::sync::OnceLock;

use xz_bridges::weather::WeatherSnapshot;
use xz_core::{current_clock_datetime, ClockModuleConfig, ClockTimezone, WidgetTheme};
use xz_render::{
    dcomp::{color, Font, Graphics},
    geometry::Rect,
};

use super::{
    pages::PageCtx,
    theme::{NativeTheme, Rgba},
    widgets::{
        draw_action_row, draw_card_frame, draw_compact_button_ex, draw_section_label,
        draw_segmented_control_anim, draw_toggle_row_ex, Action, HitBox,
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GalleryCategory {
    All = 0,
    MacOs = 1,
    Utilities = 2,
    Plugins = 3,
}

impl GalleryCategory {
    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => Self::MacOs,
            2 => Self::Utilities,
            3 => Self::Plugins,
            _ => Self::All,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::MacOs => "macOS 小组件",
            Self::Utilities => "效率工具",
            Self::Plugins => "插件扩展",
        }
    }

    pub fn label_for(self, lang: xz_core::UiLang) -> &'static str {
        if !lang.is_en() {
            return self.label();
        }
        match self {
            Self::All => "All",
            Self::MacOs => "macOS Widgets",
            Self::Utilities => "Utilities",
            Self::Plugins => "Plugins",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WidgetIconKind {
    WidgetStack,
    Notifications,
    MacDock,
    Weather,
    SunArc,
    Batteries,
    ClockCalendar,
    WorldClock,
    CompactStats,
    QuickControls,
    Photos,
    FileBox,
    SysMonitor,
    NotesTodo,
    MiniMedia,
    DesktopLyrics,
    FocusTimer,
    Storage,
    Countdown,
    Clipboard,
    StickyNote,
    AppLauncher,
    GeminiChat,
    ExternalPlugin,
}

#[derive(Clone, Debug)]
pub struct GalleryItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub category: GalleryCategory,
    pub icon: WidgetIconKind,
    pub has_folder: bool,
    pub has_city: bool,
    pub has_compact_toggle: bool,
}

pub fn builtin_gallery_items() -> Vec<GalleryItem> {
    vec![
        GalleryItem {
            id: "builtin.widget_stack".into(),
            title: "智能堆叠悬浮窗".into(),
            subtitle: "iOS 27 自适应尺寸卡片堆叠，滚轮/拖动智能切页".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::WidgetStack,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.notifications".into(),
            title: "液态玻璃通知窗".into(),
            subtitle: "iOS 风格通知卡片堆叠，单击展开、双击唤起已登录软件并移除".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::Notifications,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.gemini_chat".into(),
            title: "Gemini AI 对话窗".into(),
            subtitle: "原生流式 AI 助手卡片，与灵动岛共享多轮上下文（支持自定义反代）".into(),
            category: GalleryCategory::Utilities,
            icon: WidgetIconKind::GeminiChat,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.mac_dock".into(),
            title: "Mac 程序坞".into(),
            subtitle: "MyDockFinder 级液态玻璃 Dock 与抛物线放大".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::MacDock,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.weather".into(),
            title: "天气预报".into(),
            subtitle: "6 小时逐时预报、5 日温差条与方形详情".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::Weather,
            has_folder: false,
            has_city: true,
            has_compact_toggle: true,
        },
        GalleryItem {
            id: "builtin.sun_arc".into(),
            title: "日出日落".into(),
            subtitle: "实时金色太阳弧线轨迹与昼夜地平线".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::SunArc,
            has_folder: false,
            has_city: true,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.batteries".into(),
            title: "设备电量".into(),
            subtitle: "本机电源与 2.4G / 蓝牙无线外设电量".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::Batteries,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.clock_calendar".into(),
            title: "时钟日历".into(),
            subtitle: "瑞士模拟表盘与圆形日期微格月历".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::ClockCalendar,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.world_clock".into(),
            title: "世界时钟".into(),
            subtitle: "多城市实时时间、相对时差与昼夜光点".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::WorldClock,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.compact_stats".into(),
            title: "紧凑系统胶囊".into(),
            subtitle: "CPU / GPU / RAM / I/O 四色极简横条".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::CompactStats,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.quick_controls".into(),
            title: "快捷控制方砖".into(),
            subtitle: "静音、置顶、主题与设置圆形开关".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::QuickControls,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.photos".into(),
            title: "照片精选相框".into(),
            subtitle: "全出血液态玻璃相框与本地相册轮播".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::Photos,
            has_folder: true,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.mini_media".into(),
            title: "音乐微件".into(),
            subtitle: "封面、实时歌词与横向 / 方形播控切换".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::MiniMedia,
            has_folder: false,
            has_city: false,
            has_compact_toggle: true,
        },
        GalleryItem {
            id: "builtin.file_box".into(),
            title: "文件收纳盒（主实例）".into(),
            subtitle: "桌面文件夹 48px 原生图标与拖入快取".into(),
            category: GalleryCategory::Utilities,
            icon: WidgetIconKind::FileBox,
            has_folder: true,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.file_box:work".into(),
            title: "工作区收纳盒".into(),
            subtitle: "独立项目目录映射与贴边自动收起".into(),
            category: GalleryCategory::Utilities,
            icon: WidgetIconKind::FileBox,
            has_folder: true,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.sys_monitor".into(),
            title: "性能波形监控".into(),
            subtitle: "Catmull-Rom 实时双线波形与硬件吞吐".into(),
            category: GalleryCategory::Utilities,
            icon: WidgetIconKind::SysMonitor,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.notes_todo".into(),
            title: "提醒事项与速记".into(),
            subtitle: "macOS 无边框待办清单与剪贴板一键记".into(),
            category: GalleryCategory::Utilities,
            icon: WidgetIconKind::NotesTodo,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.desktop_lyrics".into(),
            title: "独立桌面歌词条".into(),
            subtitle: "QQ 音乐级全透明描边、卡拉 OK 扫色与穿透锁定".into(),
            category: GalleryCategory::Utilities,
            icon: WidgetIconKind::DesktopLyrics,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.focus_timer".into(),
            title: "专注计时器".into(),
            subtitle: "macOS 27 环形液态进度倒计时与到时提示音".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::FocusTimer,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.storage".into(),
            title: "磁盘存储空间".into(),
            subtitle: "macOS 风格各分区容量条与一键直达资源管理器".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::Storage,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.countdown".into(),
            title: "倒数日日程".into(),
            subtitle: "重要目标日期倒计时，自动联动时钟日历红球".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::Countdown,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.clipboard".into(),
            title: "剪贴板胶囊".into(),
            subtitle: "实时复制历史速览、一键回写与图钉置顶收藏".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::Clipboard,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.sticky_note".into(),
            title: "液态便签贴纸".into(),
            subtitle: "5 款淡彩玻璃便签卡，支持原生多行中文编辑".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::StickyNote,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
        GalleryItem {
            id: "builtin.app_launcher".into(),
            title: "快捷应用启动台".into(),
            subtitle: "2×4 液态玻璃图标网格，拖入软件即刻固定".into(),
            category: GalleryCategory::MacOs,
            icon: WidgetIconKind::AppLauncher,
            has_folder: false,
            has_city: false,
            has_compact_toggle: false,
        },
    ]
}

pub fn draw_widget_icon(g: &Graphics, kind: WidgetIconKind, rect: Rect, t: &NativeTheme) {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let cx = rect.left + w * 0.5;
    let cy = rect.top + h * 0.5;
    let accent_hex = match kind {
        WidgetIconKind::WidgetStack => 0x8B5CF6,
        WidgetIconKind::Notifications => 0x38BDF8,
        WidgetIconKind::MacDock => 0x3B82F6,
        WidgetIconKind::Weather => 0x38BDF8,
        WidgetIconKind::SunArc => 0xF59E0B,
        WidgetIconKind::Batteries => 0x22C55E,
        WidgetIconKind::ClockCalendar => 0xEF4444,
        WidgetIconKind::WorldClock => 0x6366F1,
        WidgetIconKind::CompactStats => 0x0EA5E9,
        WidgetIconKind::QuickControls => 0x1677FF,
        WidgetIconKind::Photos => 0xEC4899,
        WidgetIconKind::FileBox => 0x3B82F6,
        WidgetIconKind::SysMonitor => 0x10B981,
        WidgetIconKind::NotesTodo => 0xF97316,
        WidgetIconKind::MiniMedia => 0xF43F5E,
        WidgetIconKind::DesktopLyrics => 0x22C55E,
        WidgetIconKind::FocusTimer => 0x10B981,
        WidgetIconKind::Storage => 0x3B82F6,
        WidgetIconKind::Countdown => 0xEF4444,
        WidgetIconKind::Clipboard => 0x06B6D4,
        WidgetIconKind::StickyNote => 0xF59E0B,
        WidgetIconKind::AppLauncher => 0x6366F1,
        WidgetIconKind::GeminiChat => 0x3B82F6,
        WidgetIconKind::ExternalPlugin => 0x14B8A6,
    };
    let bg = Rgba::hex(accent_hex, if t.is_light { 0.14 } else { 0.20 });
    let fg = Rgba::hex(accent_hex, 0.96).d2d();
    g.rounded(rect, 8.0, bg.d2d());
    g.border_width(
        rect,
        8.0,
        0.9,
        Rgba::hex(accent_hex, if t.is_light { 0.24 } else { 0.30 }).d2d(),
    );

    match kind {
        WidgetIconKind::WidgetStack => {
            g.rounded(
                Rect::xywh(cx - 5.5, cy - 7.5, 11.0, 3.0),
                1.5,
                Rgba::hex(accent_hex, 0.45).d2d(),
            );
            g.rounded(
                Rect::xywh(cx - 6.8, cy - 4.0, 13.6, 3.2),
                1.6,
                Rgba::hex(accent_hex, 0.72).d2d(),
            );
            g.rounded(Rect::xywh(cx - 8.0, cy - 0.2, 16.0, 8.2), 3.0, fg);
        }
        WidgetIconKind::Notifications => {
            g.rounded(Rect::xywh(cx - 8.0, cy - 6.5, 16.0, 5.5), 2.6, fg);
            g.rounded(
                Rect::xywh(cx - 8.0, cy + 1.0, 16.0, 5.5),
                2.6,
                Rgba::hex(accent_hex, 0.58).d2d(),
            );
            g.fill_circle(cx + 6.5, cy - 5.5, 2.2, color(0xEF4444, 0.96));
        }
        WidgetIconKind::MacDock => {
            g.border_width(Rect::xywh(cx - 8.5, cy + 1.0, 17.0, 5.5), 2.5, 1.3, fg);
            for dx in [-5.5f32, -1.8, 1.8, 5.5] {
                g.rounded(Rect::xywh(cx + dx - 1.3, cy - 3.5, 2.6, 3.2), 0.9, fg);
            }
        }
        WidgetIconKind::Weather => {
            g.fill_circle(cx + 3.2, cy - 3.0, 3.2, color(0xFBBF24, 0.96));
            g.rounded(Rect::xywh(cx - 7.5, cy - 0.5, 13.0, 6.2), 3.1, fg);
            g.fill_circle(cx - 2.2, cy - 1.2, 3.4, fg);
        }
        WidgetIconKind::SunArc => {
            g.line((cx - 8.0, cy + 3.5), (cx + 8.0, cy + 3.5), 1.3, fg);
            g.stroke_circle(cx, cy + 2.5, 5.5, 1.3, fg);
            g.fill_circle(cx, cy - 3.0, 2.2, color(0xFBBF24, 1.0));
        }
        WidgetIconKind::Batteries => {
            g.border_width(Rect::xywh(cx - 8.5, cy - 4.5, 15.0, 9.0), 2.5, 1.3, fg);
            g.rounded(Rect::xywh(cx + 7.2, cy - 2.0, 1.8, 4.0), 0.9, fg);
            g.rounded(Rect::xywh(cx - 6.5, cy - 2.5, 9.0, 5.0), 1.2, fg);
        }
        WidgetIconKind::ClockCalendar => {
            g.border_width(Rect::xywh(cx - 7.5, cy - 7.0, 15.0, 14.0), 3.0, 1.3, fg);
            g.line((cx - 7.0, cy - 2.5), (cx + 7.0, cy - 2.5), 1.2, fg);
            g.fill_circle(cx - 3.0, cy + 2.0, 1.4, fg);
            g.fill_circle(cx + 2.5, cy + 2.0, 2.0, fg);
        }
        WidgetIconKind::WorldClock => {
            g.stroke_circle(cx, cy, 7.2, 1.3, fg);
            g.line((cx - 7.0, cy), (cx + 7.0, cy), 1.0, fg);
            g.line((cx, cy - 7.0), (cx, cy + 7.0), 1.0, fg);
        }
        WidgetIconKind::CompactStats => {
            for (i, h_bar) in [9.0f32, 13.0, 7.0, 11.0].into_iter().enumerate() {
                let bx = cx - 7.2 + i as f32 * 4.2;
                g.rounded(Rect::xywh(bx, cy + 6.5 - h_bar, 2.5, h_bar), 1.2, fg);
            }
        }
        WidgetIconKind::QuickControls => {
            for (dx, dy, fill) in [
                (-4.0f32, -4.0f32, true),
                (4.0, -4.0, false),
                (-4.0, 4.0, false),
                (4.0, 4.0, true),
            ] {
                if fill {
                    g.fill_circle(cx + dx, cy + dy, 3.0, fg);
                } else {
                    g.stroke_circle(cx + dx, cy + dy, 2.8, 1.2, fg);
                }
            }
        }
        WidgetIconKind::Photos => {
            g.border_width(Rect::xywh(cx - 8.0, cy - 6.5, 16.0, 13.0), 3.0, 1.3, fg);
            g.fill_circle(cx - 3.5, cy - 2.2, 1.8, fg);
            g.line((cx - 6.0, cy + 4.5), (cx - 1.0, cy - 0.5), 1.3, fg);
            g.line((cx - 1.0, cy - 0.5), (cx + 5.5, cy + 4.5), 1.3, fg);
        }
        WidgetIconKind::FileBox => {
            g.border_width(Rect::xywh(cx - 8.0, cy - 5.0, 16.0, 11.5), 2.5, 1.3, fg);
            g.rounded(Rect::xywh(cx - 8.0, cy - 7.0, 7.0, 3.0), 1.2, fg);
        }
        WidgetIconKind::SysMonitor => {
            let pts = [
                (cx - 7.5, cy + 2.5),
                (cx - 3.5, cy - 3.5),
                (cx, cy + 1.0),
                (cx + 3.5, cy - 5.0),
                (cx + 7.5, cy + 2.0),
            ];
            for seg in pts.windows(2) {
                g.line(seg[0], seg[1], 1.5, fg);
            }
        }
        WidgetIconKind::NotesTodo => {
            for dy in [-4.0f32, 0.5, 5.0] {
                g.fill_circle(cx - 6.0, cy + dy, 1.4, fg);
                g.line((cx - 2.5, cy + dy), (cx + 7.0, cy + dy), 1.3, fg);
            }
        }
        WidgetIconKind::MiniMedia => {
            g.line((cx - 3.5, cy - 5.5), (cx + 6.0, cy), 1.6, fg);
            g.line((cx + 6.0, cy), (cx - 3.5, cy + 5.5), 1.6, fg);
            g.line((cx - 3.5, cy + 5.5), (cx - 3.5, cy - 5.5), 1.6, fg);
        }
        WidgetIconKind::DesktopLyrics => {
            g.line((cx - 5.0, cy - 4.5), (cx + 5.0, cy - 4.5), 1.3, fg);
            g.line((cx - 8.0, cy), (cx + 8.0, cy), 2.0, fg);
            g.line((cx - 4.5, cy + 4.5), (cx + 4.5, cy + 4.5), 1.3, fg);
        }
        WidgetIconKind::FocusTimer => {
            g.stroke_circle(cx, cy, 7.0, 1.5, fg);
            g.line((cx, cy), (cx, cy - 4.5), 1.5, fg);
            g.line((cx, cy), (cx + 3.2, cy + 1.5), 1.3, fg);
        }
        WidgetIconKind::Storage => {
            g.border_width(Rect::xywh(cx - 8.0, cy - 5.0, 16.0, 10.0), 2.5, 1.3, fg);
            g.rounded(Rect::xywh(cx - 5.5, cy + 0.5, 8.0, 2.4), 1.2, fg);
            g.fill_circle(cx + 5.0, cy + 1.7, 1.3, fg);
        }
        WidgetIconKind::Countdown => {
            g.border_width(Rect::xywh(cx - 7.5, cy - 6.5, 15.0, 13.0), 3.0, 1.3, fg);
            g.rounded(Rect::xywh(cx - 5.5, cy - 4.5, 11.0, 3.0), 1.2, fg);
            g.fill_circle(cx, cy + 2.5, 2.4, fg);
        }
        WidgetIconKind::Clipboard => {
            g.border_width(Rect::xywh(cx - 6.5, cy - 5.5, 13.0, 13.0), 2.5, 1.3, fg);
            g.rounded(Rect::xywh(cx - 3.5, cy - 7.5, 7.0, 3.2), 1.2, fg);
            g.line((cx - 3.5, cy), (cx + 3.5, cy), 1.2, fg);
            g.line((cx - 3.5, cy + 3.5), (cx + 2.0, cy + 3.5), 1.2, fg);
        }
        WidgetIconKind::StickyNote => {
            g.rounded(
                Rect::xywh(cx - 7.0, cy - 7.0, 14.0, 14.0),
                3.0,
                Rgba::hex(accent_hex, 0.32).d2d(),
            );
            g.border_width(Rect::xywh(cx - 7.0, cy - 7.0, 14.0, 14.0), 3.0, 1.3, fg);
            g.line((cx - 4.0, cy - 2.0), (cx + 4.0, cy - 2.0), 1.2, fg);
            g.line((cx - 4.0, cy + 2.0), (cx + 2.5, cy + 2.0), 1.2, fg);
        }
        WidgetIconKind::AppLauncher => {
            for (dx, dy) in [(-4.2f32, -4.2f32), (4.2, -4.2), (-4.2, 4.2), (4.2, 4.2)] {
                g.rounded(Rect::xywh(cx + dx - 2.4, cy + dy - 2.4, 4.8, 4.8), 1.4, fg);
            }
        }
        WidgetIconKind::GeminiChat => {
            g.line((cx, cy - 6.5), (cx, cy + 6.5), 1.8, fg);
            g.line((cx - 6.5, cy), (cx + 6.5, cy), 1.8, fg);
            g.fill_circle(cx, cy, 2.5, fg);
        }
        WidgetIconKind::ExternalPlugin => {
            g.border_width(Rect::xywh(cx - 6.5, cy - 6.5, 13.0, 13.0), 4.0, 1.3, fg);
            g.fill_circle(cx, cy, 2.5, fg);
        }
    }
}

/// Renders an unmistakable live Direct2D miniature desktop preview directly inside each
/// Widget Gallery card, reflecting real time, cached weather, theme tint, and clarity.
pub fn draw_widget_live_preview(
    g: &Graphics,
    item: &GalleryItem,
    stage: Rect,
    theme: WidgetTheme,
    clarity: f32,
    wx: &WeatherSnapshot,
    t: &NativeTheme,
) {
    let w = stage.right - stage.left;
    let h = stage.bottom - stage.top;
    // Soft ambient desktop wallpaper backdrop inside the preview frame
    let stage_bg = if t.is_light {
        Rgba::hex(0xDFE7F2, 0.92)
    } else {
        Rgba::hex(0x0D1320, 0.94)
    };
    g.rounded(stage, 12.0, stage_bg.d2d());
    // Subtle decorative ambient orb behind miniature glass so refraction/clarity is palpable
    let orb_a = (0.34 - clarity * 0.14).clamp(0.14, 0.36);
    g.fill_circle(
        stage.left + w * 0.24,
        stage.top + h * 0.32,
        h * 0.36,
        Rgba::hex(0x2563EB, orb_a).d2d(),
    );
    g.fill_circle(
        stage.right - w * 0.22,
        stage.bottom - h * 0.24,
        h * 0.32,
        Rgba::hex(0x0EA5E9, orb_a * 0.85).d2d(),
    );

    let mini_light = theme == WidgetTheme::LiquidGlassLight;
    let mini_black = theme == WidgetTheme::PureBlackGlass;
    let glass_a = (0.38 + clarity * 0.36).clamp(0.32, 0.84);
    let card_fill = if mini_black {
        color(0x000000, 0.88)
    } else if mini_light {
        color(0xF8FAFC, (glass_a + 0.12).min(0.90))
    } else {
        color(0x131B2B, glass_a)
    };
    let card_rim = if mini_light {
        color(0xFFFFFF, 0.72)
    } else {
        color(0xFFFFFF, 0.24)
    };
    let ink = if mini_light {
        color(0x0F172A, 0.94)
    } else {
        color(0xF8FAFC, 0.95)
    };
    let muted = if mini_light {
        color(0x475569, 0.85)
    } else {
        color(0x94A3B8, 0.85)
    };

    let card = match item.icon {
        WidgetIconKind::MacDock => {
            Rect::xywh(stage.left + 14.0, stage.bottom - 38.0, w - 28.0, 28.0)
        }
        WidgetIconKind::CompactStats => Rect::xywh(
            stage.left + 12.0,
            stage.top + (h - 32.0) * 0.5,
            w - 24.0,
            32.0,
        ),
        WidgetIconKind::DesktopLyrics => Rect::xywh(
            stage.left + 14.0,
            stage.top + (h - 36.0) * 0.5,
            w - 28.0,
            36.0,
        ),
        WidgetIconKind::SunArc | WidgetIconKind::QuickControls | WidgetIconKind::Photos => {
            let side = (h - 18.0).min(w - 28.0);
            Rect::xywh(
                stage.left + (w - side) * 0.5,
                stage.top + (h - side) * 0.5,
                side,
                side,
            )
        }
        _ => Rect::xywh(stage.left + 16.0, stage.top + 10.0, w - 32.0, h - 20.0),
    };
    let rad = match item.icon {
        WidgetIconKind::CompactStats | WidgetIconKind::DesktopLyrics => {
            (card.bottom - card.top) * 0.5
        }
        WidgetIconKind::MacDock => 11.0,
        _ => 13.0,
    };
    g.rounded(card, rad, card_fill);
    g.border_width(card, rad, 1.0, card_rim);

    let cw = card.right - card.left;
    let ch = card.bottom - card.top;
    match item.icon {
        WidgetIconKind::MacDock => {
            let colors = [0x3B82F6u32, 0x22C55E, 0xF59E0B, 0xEC4899, 0x6366F1];
            let slot = 16.0;
            let gap = 6.0;
            let total = colors.len() as f32 * slot + (colors.len() - 1) as f32 * gap + 18.0;
            let mut sx = card.left + (cw - total) * 0.5;
            let sy = card.top + 4.0;
            for (i, hex) in colors.into_iter().enumerate() {
                let s = if i == 2 { 19.0 } else { slot };
                g.rounded(
                    Rect::xywh(sx, sy - (s - slot) * 0.8, s, s),
                    4.5,
                    color(hex, 0.92),
                );
                if i == 0 || i == 2 {
                    g.fill_circle(sx + s * 0.5, card.bottom - 3.2, 1.3, ink);
                }
                sx += s + gap;
            }
            g.line((sx, card.top + 6.0), (sx, card.bottom - 6.0), 0.9, muted);
            g.rounded(
                Rect::xywh(sx + 5.0, sy + 1.0, 14.0, 14.0),
                3.5,
                color(0x94A3B8, 0.60),
            );
        }
        WidgetIconKind::Weather => {
            g.text(
                &format!("{}  {:.0}°", wx.city, wx.temp_c),
                Rect::xywh(card.left + 10.0, card.top + 6.0, cw - 36.0, 20.0),
                Font::Ui,
                ink,
                false,
            );
            g.fill_circle(
                card.right - 16.0,
                card.top + 16.0,
                5.0,
                color(0xFBBF24, 0.96),
            );
            // Mini 5-day thermal range bars
            for i in 0..3 {
                let y = card.top + 34.0 + i as f32 * 16.0;
                g.rounded(Rect::xywh(card.left + 10.0, y, 24.0, 5.0), 2.5, muted);
                let bx = card.left + 44.0;
                let bw = (cw - 60.0).max(36.0);
                g.rounded(Rect::xywh(bx, y + 1.0, bw, 3.5), 1.7, color(0xFFFFFF, 0.14));
                let off = i as f32 * 0.12;
                g.rounded(
                    Rect::xywh(bx + bw * off, y + 1.0, bw * 0.52, 3.5),
                    1.7,
                    color(0x38BDF8, 0.92),
                );
                g.rounded(
                    Rect::xywh(bx + bw * (off + 0.24), y + 1.0, bw * 0.28, 3.5),
                    1.7,
                    color(0xFBBF24, 0.95),
                );
            }
        }
        WidgetIconKind::SunArc => {
            g.text(
                &wx.sunrise,
                Rect::xywh(card.left + 8.0, card.top + 6.0, cw - 16.0, 18.0),
                Font::BoldMono,
                ink,
                false,
            );
            let hy = card.top + ch * 0.64;
            g.line((card.left + 8.0, hy), (card.right - 8.0, hy), 0.9, muted);
            let mut prev = (card.left + 10.0, hy + 5.0);
            for s in 1..=14 {
                let frac = s as f32 / 14.0;
                let px = card.left + 10.0 + (cw - 20.0) * frac;
                let py = hy - ((frac - 0.5) * std::f32::consts::TAU * 0.72).cos() * (ch * 0.19);
                g.line(prev, (px, py), 1.6, color(0xFBBF24, 0.94));
                prev = (px, py);
            }
            g.fill_circle(
                card.left + cw * 0.56,
                hy - ch * 0.17,
                3.2,
                color(0xFFFBEB, 1.0),
            );
            g.text(
                &format!("日落 {}", wx.sunset),
                Rect::xywh(card.left + 8.0, card.bottom - 18.0, cw - 16.0, 14.0),
                Font::MicroMono,
                muted,
                false,
            );
        }
        WidgetIconKind::Batteries => {
            let rows = [
                ("此电脑", 1.0f32, 0x34D399u32),
                ("无线鼠标", 0.74, 0x34D399),
                ("无线键盘", 0.22, 0xF59E0B),
            ];
            for (i, (name, frac, col)) in rows.into_iter().enumerate() {
                let y = card.top + 10.0 + i as f32 * 24.0;
                g.text(
                    name,
                    Rect::xywh(card.left + 10.0, y, 70.0, 16.0),
                    Font::MicroMono,
                    ink,
                    false,
                );
                let bx = card.right - 34.0;
                g.border_width(Rect::xywh(bx, y + 3.0, 22.0, 10.0), 2.5, 1.0, muted);
                g.rounded(
                    Rect::xywh(bx + 2.0, y + 5.0, (18.0 * frac).max(3.0), 6.0),
                    1.5,
                    color(col, 0.94),
                );
            }
        }
        WidgetIconKind::ClockCalendar => {
            let now = current_clock_datetime(&ClockModuleConfig::default());
            let r = (ch * 0.34).clamp(18.0, 28.0);
            let dcx = card.left + cw * 0.28;
            let dcy = card.top + ch * 0.5;
            g.stroke_circle(dcx, dcy, r, 1.1, muted);
            let min_a =
                f32::from(now.minute) * std::f32::consts::TAU / 60.0 - std::f32::consts::FRAC_PI_2;
            let hr_a = (f32::from(now.hour24 % 12) + f32::from(now.minute) / 60.0)
                * std::f32::consts::TAU
                / 12.0
                - std::f32::consts::FRAC_PI_2;
            g.line(
                (dcx, dcy),
                (dcx + hr_a.cos() * r * 0.48, dcy + hr_a.sin() * r * 0.48),
                1.8,
                ink,
            );
            g.line(
                (dcx, dcy),
                (dcx + min_a.cos() * r * 0.72, dcy + min_a.sin() * r * 0.72),
                1.3,
                ink,
            );
            g.fill_circle(dcx, dcy, 2.0, color(0x1677FF, 1.0));
            // Right mini calendar grid
            let gx = card.left + cw * 0.55;
            for row in 0..4 {
                for col in 0..5 {
                    let cx = gx + col as f32 * 13.0;
                    let cy = card.top + 18.0 + row as f32 * 15.0;
                    let today = row == 1 && col == 3;
                    g.fill_circle(
                        cx,
                        cy,
                        if today { 4.2 } else { 2.4 },
                        if today {
                            color(0x1677FF, 0.96)
                        } else {
                            color(0x94A3B8, 0.45)
                        },
                    );
                }
            }
        }
        WidgetIconKind::WorldClock => {
            let cities = [("上海", 480i16), ("东京", 540), ("纽约", -300)];
            for (i, (label, off)) in cities.into_iter().enumerate() {
                let dt = current_clock_datetime(&ClockModuleConfig {
                    timezone: ClockTimezone::UtcOffset {
                        minutes: off,
                        label: label.into(),
                    },
                    use_24h: true,
                    show_seconds: false,
                    show_tz_tag: false,
                });
                let y = card.top + 10.0 + i as f32 * 24.0;
                g.text(
                    label,
                    Rect::xywh(card.left + 10.0, y, 60.0, 16.0),
                    Font::MicroMono,
                    muted,
                    false,
                );
                g.text_right(
                    &format!("{:02}:{:02}", dt.hour24, dt.minute),
                    Rect::xywh(card.right - 68.0, y, 58.0, 16.0),
                    Font::BoldMono,
                    ink,
                );
            }
        }
        WidgetIconKind::CompactStats => {
            let items = [
                ("40%", 0.40f32, 0x3B82F6u32),
                ("51%", 0.51, 0x22C55E),
                ("35%", 0.35, 0x818CF8),
                ("52%", 0.52, 0xF59E0B),
            ];
            let slot_w = (cw - 24.0) / 4.0;
            for (i, (txt, frac, col)) in items.into_iter().enumerate() {
                let x = card.left + 10.0 + i as f32 * slot_w;
                g.text(
                    txt,
                    Rect::xywh(x, card.top + 4.0, slot_w - 4.0, 14.0),
                    Font::MicroMono,
                    ink,
                    true,
                );
                g.rounded(
                    Rect::xywh(x + 3.0, card.bottom - 8.0, (slot_w - 8.0) * frac, 3.0),
                    1.5,
                    color(col, 0.95),
                );
            }
        }
        WidgetIconKind::QuickControls => {
            let gap = 8.0;
            let d = ((cw - 24.0 - gap) * 0.5).min((ch - 24.0 - gap) * 0.5);
            for (idx, active) in [true, false, false, true].into_iter().enumerate() {
                let col = idx % 2;
                let row = idx / 2;
                let cx = card.left + 12.0 + col as f32 * (d + gap) + d * 0.5;
                let cy = card.top + 12.0 + row as f32 * (d + gap) + d * 0.5;
                g.fill_circle(
                    cx,
                    cy,
                    d * 0.46,
                    if active {
                        color(0x1677FF, 0.92)
                    } else {
                        color(0x94A3B8, 0.30)
                    },
                );
            }
        }
        WidgetIconKind::Photos => {
            let inner = Rect::xywh(card.left + 4.0, card.top + 4.0, cw - 8.0, ch - 8.0);
            g.rounded(inner, 10.0, color(0x1E3A5F, 0.92));
            g.fill_circle(
                inner.left + 20.0,
                inner.top + 20.0,
                7.0,
                color(0xFDE68A, 0.92),
            );
            g.rounded(
                Rect::xywh(inner.left + 6.0, inner.bottom - 20.0, cw - 20.0, 12.0),
                6.0,
                color(0x0B101A, 0.58),
            );
        }
        WidgetIconKind::FileBox => {
            for row in 0..2 {
                for col in 0..4 {
                    let fx = card.left + 14.0 + col as f32 * ((cw - 28.0) / 4.0);
                    let fy = card.top + 14.0 + row as f32 * 32.0;
                    g.rounded(
                        Rect::xywh(fx, fy, 20.0, 16.0),
                        4.0,
                        if row == 0 && col < 2 {
                            color(0x38BDF8, 0.80)
                        } else {
                            color(0x94A3B8, 0.52)
                        },
                    );
                }
            }
        }
        WidgetIconKind::SysMonitor => {
            let pts = [
                (card.left + 12.0, card.bottom - 22.0),
                (card.left + cw * 0.28, card.top + 30.0),
                (card.left + cw * 0.50, card.bottom - 28.0),
                (card.left + cw * 0.72, card.top + 22.0),
                (card.right - 12.0, card.bottom - 30.0),
            ];
            for seg in pts.windows(2) {
                g.line(seg[0], seg[1], 1.8, color(0x38BDF8, 0.92));
            }
            g.rounded(
                Rect::xywh(
                    card.left + 12.0,
                    card.bottom - 12.0,
                    (cw - 24.0) * 0.62,
                    4.0,
                ),
                2.0,
                color(0x34D399, 0.88),
            );
        }
        WidgetIconKind::NotesTodo => {
            for (i, done) in [true, false, false].into_iter().enumerate() {
                let y = card.top + 14.0 + i as f32 * 22.0;
                if done {
                    g.fill_circle(card.left + 16.0, y + 4.0, 4.5, color(0x1677FF, 0.92));
                } else {
                    g.stroke_circle(card.left + 16.0, y + 4.0, 4.2, 1.2, muted);
                }
                g.rounded(
                    Rect::xywh(card.left + 28.0, y + 1.5, cw - 44.0 - i as f32 * 14.0, 5.0),
                    2.5,
                    if done { muted } else { ink },
                );
            }
        }
        WidgetIconKind::MiniMedia => {
            g.rounded(
                Rect::xywh(card.left + 10.0, card.top + 14.0, 42.0, 42.0),
                9.0,
                color(0xF43F5E, 0.78),
            );
            g.rounded(
                Rect::xywh(
                    card.left + 60.0,
                    card.top + 18.0,
                    (cw - 76.0).max(24.0),
                    7.0,
                ),
                3.5,
                ink,
            );
            g.rounded(
                Rect::xywh(
                    card.left + 60.0,
                    card.top + 32.0,
                    (cw - 96.0).max(20.0),
                    5.0,
                ),
                2.5,
                muted,
            );
            g.rounded(
                Rect::xywh(
                    card.left + 60.0,
                    card.bottom - 18.0,
                    (cw - 74.0).max(24.0),
                    3.5,
                ),
                1.7,
                color(0x38BDF8, 0.90),
            );
        }
        WidgetIconKind::DesktopLyrics => {
            g.rounded(
                Rect::xywh(card.left + cw * 0.18, card.top + 9.0, cw * 0.64, 7.0),
                3.5,
                ink,
            );
            g.rounded(
                Rect::xywh(card.left + cw * 0.28, card.top + 21.0, cw * 0.44, 4.5),
                2.2,
                muted,
            );
        }
        WidgetIconKind::WidgetStack => {
            // Layered iOS 27 Smart Stack cards + right pagination dots
            let back = Rect::xywh(card.left + 12.0, card.top + 8.0, cw - 28.0, ch - 26.0);
            let front = Rect::xywh(card.left + 8.0, card.top + 16.0, cw - 24.0, ch - 24.0);
            g.rounded(back, 12.0, color(0x8B5CF6, 0.22));
            g.rounded(
                front,
                12.0,
                color(0x1E293B, if t.is_light { 0.14 } else { 0.45 }),
            );
            g.border_width(front, 12.0, 0.9, color(0xFFFFFF, 0.22));
            g.text(
                "15°",
                Rect::xywh(front.left + 10.0, front.top + 8.0, 48.0, 26.0),
                Font::Title,
                ink,
                false,
            );
            g.text(
                "Stack · 4",
                Rect::xywh(front.left + 10.0, front.bottom - 20.0, 78.0, 14.0),
                Font::MicroMono,
                muted,
                false,
            );
            for i in 0..4 {
                g.fill_circle(
                    card.right - 8.0,
                    card.top + ch * 0.32 + i as f32 * 9.0,
                    if i == 0 { 2.4 } else { 1.6 },
                    if i == 0 { color(0x38BDF8, 0.96) } else { muted },
                );
            }
        }
        WidgetIconKind::Notifications => {
            // Stacked iOS Liquid Glass notification cards preview
            for (idx, (badge, title, sub)) in [
                (0x22C55E_u32, "充电已完成", "电池已充至上限 90%"),
                (0x0EA5E9_u32, "QQ 群消息", "15号好像 · 6分钟前"),
            ]
            .into_iter()
            .enumerate()
            {
                let cy = card.top + 8.0 + idx as f32 * 40.0;
                let nr = Rect::xywh(card.left + 6.0, cy, cw - 12.0, 34.0);
                g.rounded(
                    nr,
                    10.0,
                    color(0xFFFFFF, if t.is_light { 0.46 } else { 0.12 }),
                );
                g.rounded(
                    Rect::xywh(nr.left + 7.0, nr.top + 7.0, 20.0, 20.0),
                    6.0,
                    color(badge, 0.94),
                );
                g.text(
                    title,
                    Rect::xywh(
                        nr.left + 32.0,
                        nr.top + 4.0,
                        nr.right - nr.left - 38.0,
                        13.0,
                    ),
                    Font::MicroMono,
                    ink,
                    false,
                );
                g.text(
                    sub,
                    Rect::xywh(
                        nr.left + 32.0,
                        nr.top + 18.0,
                        nr.right - nr.left - 38.0,
                        12.0,
                    ),
                    Font::MicroMono,
                    muted,
                    false,
                );
            }
        }
        WidgetIconKind::FocusTimer => {
            let cx = card.left + cw * 0.5;
            let cy = card.top + ch * 0.46;
            g.ring(
                (cx, cy),
                (ch * 0.28).min(24.0),
                0.72,
                color(0xFFFFFF, 0.14),
                color(0x22C55E, 0.96),
            );
            g.text(
                "25:00",
                Rect::xywh(cx - 32.0, cy - 9.0, 64.0, 18.0),
                Font::BoldMono,
                ink,
                true,
            );
            g.text(
                "5m · 15m · 25m",
                Rect::xywh(card.left, card.bottom - 18.0, cw, 14.0),
                Font::MicroMono,
                muted,
                true,
            );
        }
        WidgetIconKind::Storage => {
            for (idx, (lbl, pct, col_hex)) in [
                ("C: SSD", 0.68_f32, 0x3B82F6_u32),
                ("D: Data", 0.44, 0x10B981),
            ]
            .into_iter()
            .enumerate()
            {
                let ry = card.top + 14.0 + idx as f32 * 34.0;
                g.text(
                    lbl,
                    Rect::xywh(card.left + 10.0, ry, cw - 20.0, 14.0),
                    Font::MicroMono,
                    ink,
                    false,
                );
                let bw = cw - 20.0;
                g.rounded(
                    Rect::xywh(card.left + 10.0, ry + 16.0, bw, 5.0),
                    2.5,
                    color(0xFFFFFF, 0.14),
                );
                g.rounded(
                    Rect::xywh(card.left + 10.0, ry + 16.0, bw * pct, 5.0),
                    2.5,
                    color(col_hex, 0.94),
                );
            }
        }
        WidgetIconKind::Countdown => {
            let nr = Rect::xywh(card.left + 8.0, card.top + 14.0, cw - 16.0, 34.0);
            g.rounded(
                nr,
                9.0,
                color(0xFFFFFF, if t.is_light { 0.40 } else { 0.10 }),
            );
            g.rounded(
                Rect::xywh(nr.left + 6.0, nr.top + 7.0, 3.0, 20.0),
                1.5,
                color(0xEF4444, 0.96),
            );
            g.text(
                "新年倒计时",
                Rect::xywh(nr.left + 14.0, nr.top + 4.0, 72.0, 14.0),
                Font::MicroMono,
                ink,
                false,
            );
            g.text(
                "2027-01-01",
                Rect::xywh(nr.left + 14.0, nr.top + 18.0, 72.0, 12.0),
                Font::MicroMono,
                muted,
                false,
            );
            g.text_right(
                "21天",
                Rect::xywh(nr.right - 44.0, nr.top + 8.0, 38.0, 18.0),
                Font::BoldMono,
                color(0xEF4444, 0.96),
            );
        }
        WidgetIconKind::Clipboard => {
            for (idx, txt) in ["OTP · 849201", "https://github.com/..."]
                .into_iter()
                .enumerate()
            {
                let ry = card.top + 12.0 + idx as f32 * 34.0;
                let nr = Rect::xywh(card.left + 8.0, ry, cw - 16.0, 28.0);
                g.rounded(
                    nr,
                    8.0,
                    color(0xFFFFFF, if t.is_light { 0.42 } else { 0.10 }),
                );
                g.text(
                    txt,
                    Rect::xywh(nr.left + 8.0, nr.top + 6.0, nr.right - nr.left - 16.0, 16.0),
                    Font::MicroMono,
                    ink,
                    false,
                );
            }
        }
        WidgetIconKind::StickyNote => {
            g.rounded(
                Rect::xywh(card.left + 4.0, card.top + 4.0, cw - 8.0, ch - 8.0),
                14.0,
                color(0xFDE68A, 0.24),
            );
            g.text(
                "随手记",
                Rect::xywh(card.left + 12.0, card.top + 10.0, cw - 24.0, 16.0),
                Font::Small,
                ink,
                false,
            );
            g.text(
                "• macOS 27 液态便签\n• 支持多行中文输入",
                Rect::xywh(card.left + 12.0, card.top + 30.0, cw - 24.0, 42.0),
                Font::MicroMono,
                muted,
                false,
            );
        }
        WidgetIconKind::AppLauncher => {
            let cols = 4;
            let gx = card.left + 10.0;
            let gy = card.top + 16.0;
            let cell = ((cw - 20.0 - 18.0) / 4.0).clamp(16.0, 26.0);
            for i in 0..8 {
                let c = i % cols;
                let r = i / cols;
                let bx = gx + c as f32 * (cell + 6.0);
                let by = gy + r as f32 * (cell + 8.0);
                let pal = [
                    0x3B82F6_u32,
                    0x0EA5E9,
                    0x10B981,
                    0xF59E0B,
                    0x8B5CF6,
                    0xEC4899,
                    0x6366F1,
                    0x14B8A6,
                ];
                g.rounded(Rect::xywh(bx, by, cell, cell), 7.0, color(pal[i], 0.32));
                g.border_width(
                    Rect::xywh(bx, by, cell, cell),
                    7.0,
                    0.8,
                    color(pal[i], 0.72),
                );
            }
        }
        WidgetIconKind::GeminiChat => {
            g.rounded(
                Rect::xywh(card.left + cw * 0.34, card.top + 14.0, cw * 0.56, 16.0),
                8.0,
                color(0x3B82F6, 0.36),
            );
            g.rounded(
                Rect::xywh(card.left + 10.0, card.top + 36.0, cw * 0.76, 26.0),
                9.0,
                color(0xFFFFFF, if t.is_light { 0.58 } else { 0.14 }),
            );
            g.text(
                "Gemini",
                Rect::xywh(card.left + 16.0, card.top + 40.0, 68.0, 16.0),
                Font::MicroMono,
                ink,
                false,
            );
            g.rounded(
                Rect::xywh(card.left + 10.0, card.bottom - 22.0, cw - 20.0, 14.0),
                7.0,
                color(0xFFFFFF, if t.is_light { 0.40 } else { 0.10 }),
            );
        }
        WidgetIconKind::ExternalPlugin => {
            g.text(&item.title, card, Font::Small, ink, true);
        }
    }

    // Subtle outer border for the preview stage
    g.border_width(stage, 12.0, 1.0, t.card_border.d2d());
}

/// Draws the redesigned Stitch macOS Widget Gallery page inside Settings -> Desktop Widgets.
pub fn builtin_gallery_items_cached() -> &'static [GalleryItem] {
    static CACHE: OnceLock<Vec<GalleryItem>> = OnceLock::new();
    CACHE.get_or_init(builtin_gallery_items)
}

pub fn widget_display_title(id: &str) -> Option<&'static str> {
    builtin_gallery_items_cached()
        .iter()
        .find(|it| it.id == id)
        .map(|it| it.title.as_str())
}

pub fn draw_widgets_gallery_page(
    g: &Graphics,
    t: &NativeTheme,
    ctx: &PageCtx<'_>,
    x: f32,
    y: &mut f32,
    w: f32,
    hits: &mut Vec<HitBox>,
) {
    let lang = xz_core::UiLang::from_code(&ctx.config.general.language);
    draw_section_label(
        g,
        t,
        x,
        *y,
        w,
        xz_core::tr(lang, "桌面小组件画廊", "Desktop Widget Gallery"),
    );
    *y += 28.0;

    // 1. Top Filter Bar (Apple Segmented Control: All / macOS Widgets / Utilities / Plugins)
    let filter = GalleryCategory::from_index(ctx.widget_filter);
    let seg_opts = [
        (
            GalleryCategory::All.label_for(lang),
            Action::SetWidgetFilter(0),
        ),
        (
            GalleryCategory::MacOs.label_for(lang),
            Action::SetWidgetFilter(1),
        ),
        (
            GalleryCategory::Utilities.label_for(lang),
            Action::SetWidgetFilter(2),
        ),
        (
            GalleryCategory::Plugins.label_for(lang),
            Action::SetWidgetFilter(3),
        ),
    ];
    let seg_w = w.min(440.0);
    draw_segmented_control_anim(
        g,
        t,
        Rect::xywh(x, *y, seg_w, 32.0),
        &seg_opts,
        filter as usize,
        ctx.seg("widget_filter", filter as usize),
        ctx.hovered,
        ctx.pressed,
        hits,
    );
    *y += 46.0;

    let clarity = ctx.config.personalization.liquid_glass_clarity;

    // 2. Build filtered gallery item slice (zero per-frame heap allocation for builtins)
    let mut plugin_items: Vec<GalleryItem> = Vec::new();
    for pl in ctx.plugins {
        if pl.enabled && pl.manifest.surfaces.floating_widget.enabled {
            plugin_items.push(GalleryItem {
                id: pl.manifest.id.clone(),
                title: pl.manifest.name.clone(),
                subtitle: pl.manifest.description.clone(),
                category: GalleryCategory::Plugins,
                icon: WidgetIconKind::ExternalPlugin,
                has_folder: false,
                has_city: false,
                has_compact_toggle: false,
            });
        }
    }
    let mut items: Vec<&GalleryItem> = builtin_gallery_items_cached()
        .iter()
        .filter(|it| ctx.config.ai.enabled || it.id != "builtin.gemini_chat")
        .filter(|it| filter == GalleryCategory::All || it.category == filter)
        .collect();
    for pl_item in &plugin_items {
        if filter == GalleryCategory::All || pl_item.category == filter {
            items.push(pl_item);
        }
    }

    if items.is_empty() {
        let empty_r = Rect::xywh(x, *y, w, 76.0);
        draw_card_frame(g, t, empty_r);
        g.text(
            "当前分类下暂无悬浮窗，请切换分类或在插件生态中启用插件悬浮窗",
            empty_r,
            Font::Ui,
            t.text_secondary.d2d(),
            true,
        );
        *y += 90.0;
        return;
    }

    // 3. Dual-Column macOS Widget Gallery Grid (with viewport culling & inline expanded drawer)
    let gap = 14.0;
    let cols = if w >= 620.0 { 2 } else { 1 };
    let card_w = if cols == 2 { (w - gap) * 0.5 } else { w };
    let preview_h = 104.0;
    let footer_h = 66.0;
    let card_h = preview_h + footer_h + 18.0;
    let view_top = ctx.view_rect.top - 40.0;
    let view_bottom = ctx.view_rect.bottom + 40.0;

    for row_items in items.chunks(cols) {
        let mut expanded_in_row: Option<&GalleryItem> = None;
        for &item in row_items {
            if ctx.expanded_widget_id == Some(item.id.as_str()) {
                expanded_in_row = Some(item);
            }
        }
        let row_visible = *y + card_h >= view_top && *y <= view_bottom;
        if row_visible {
            for (col_idx, &item) in row_items.iter().enumerate() {
                let cx = x + col_idx as f32 * (card_w + gap);
                let card = Rect::xywh(cx, *y, card_w, card_h);
                draw_card_frame(g, t, card);

                let wcfg = ctx.widget_config(&item.id);
                let is_open = ctx.is_widget_open(&item.id);
                let is_expanded = ctx.expanded_widget_id == Some(item.id.as_str());

                // Upper Direct Live Miniature Preview Stage (click toggles show/hide!)
                let stage = Rect::xywh(cx + 10.0, *y + 10.0, card_w - 20.0, preview_h);
                draw_widget_live_preview(
                    g,
                    item,
                    stage,
                    wcfg.theme,
                    clarity,
                    ctx.cached_weather,
                    t,
                );
                let toggle_act = Action::ToggleWidgetWindow(item.id.clone());
                hits.push(HitBox {
                    rect: stage,
                    action: toggle_act.clone(),
                    overlay: false,
                });

                // Status pill in top-right corner of preview stage
                let badge_r = Rect::xywh(stage.right - 56.0, stage.top + 8.0, 48.0, 19.0);
                g.rounded(
                    badge_r,
                    9.5,
                    if is_open {
                        t.success.with_alpha(0.92).d2d()
                    } else {
                        color(0x0B101A, 0.54)
                    },
                );
                g.text(
                    if is_open { "已显示" } else { "预览" },
                    badge_r,
                    Font::MicroMono,
                    color(0xFFFFFF, 0.96),
                    true,
                );

                // Lower Control & Identity Footer: Bespoke Icon + Title/Subtitle + Switch + Expand Chevron
                let fy = stage.bottom + 10.0;
                let icon_r = Rect::xywh(cx + 12.0, fy + 8.0, 32.0, 32.0);
                draw_widget_icon(g, item.icon, icon_r, t);

                let exp_act = Action::ToggleWidgetExpand(item.id.clone());
                let exp_r = Rect::xywh(cx + card_w - 36.0, fy + 10.0, 26.0, 26.0);
                let exp_hov = ctx.is_hov(&exp_act);
                g.rounded(
                    exp_r,
                    7.0,
                    if is_expanded {
                        t.accent_soft.d2d()
                    } else if exp_hov {
                        t.control_hover_bg.d2d()
                    } else {
                        t.control_bg.d2d()
                    },
                );
                g.text(
                    if is_expanded { "▴" } else { "▾" },
                    exp_r,
                    Font::Small,
                    if is_expanded {
                        t.link_blue.d2d()
                    } else {
                        t.text_secondary.d2d()
                    },
                    true,
                );
                hits.push(HitBox {
                    rect: exp_r,
                    action: exp_act,
                    overlay: false,
                });

                let btn_r = Rect::xywh(exp_r.left - 62.0, fy + 10.0, 56.0, 26.0);
                draw_compact_button_ex(
                    g,
                    t,
                    btn_r,
                    if is_open { "隐藏" } else { "开启" },
                    !is_open,
                    ctx.is_hov(&toggle_act),
                    ctx.is_pre(&toggle_act),
                    toggle_act,
                    hits,
                );

                let text_x = icon_r.right + 10.0;
                let text_w = (btn_r.left - text_x - 8.0).max(52.0);
                g.text(
                    &item.title,
                    Rect::xywh(text_x, fy + 4.0, text_w, 20.0),
                    Font::Ui,
                    t.text_primary.d2d(),
                    false,
                );
                g.text(
                    &item.subtitle,
                    Rect::xywh(text_x, fy + 25.0, text_w, 17.0),
                    Font::Small,
                    t.text_muted.d2d(),
                    false,
                );
            }
        }

        *y += card_h + 14.0;

        // Inline Expanded Configuration Drawer right below the row with spring height reveal
        if let Some(exp_item) = expanded_in_row {
            let drawer_t = ctx.widget_drawer_t.clamp(0.0, 1.0);
            let wcfg = ctx.widget_config(&exp_item.id);
            let extra_rows = usize::from(exp_item.has_folder)
                + usize::from(exp_item.has_city)
                + usize::from(exp_item.has_compact_toggle);
            let total_rows = 4 + extra_rows;
            let rh = ctx.row_h().min(54.0);
            let full_drawer_h = 40.0 + total_rows as f32 * rh;
            let anim_drawer_h = (full_drawer_h * drawer_t).max(0.0);
            let drawer_clip = Rect::xywh(x, *y, w, anim_drawer_h);
            let drawer = Rect::xywh(x, *y, w, full_drawer_h);
            if drawer_t > 0.02 && *y + anim_drawer_h >= view_top && *y <= view_bottom {
                let mut drawer_hits = Vec::new();
                g.with_clip(drawer_clip, || {
                    if drawer_t < 0.99 {
                        g.fade_layer(drawer_clip, drawer_t);
                    }
                    draw_card_frame(g, t, drawer);
                    g.border_width(drawer, 12.0, 1.0, t.accent.with_alpha(0.36).d2d());
                    g.text(
                        &format!("{} · 精细设置", exp_item.title),
                        Rect::xywh(x + 16.0, *y + 9.0, w - 120.0, 22.0),
                        Font::Section,
                        t.link_blue.d2d(),
                        false,
                    );
                    let reset_act = Action::WidgetResetLayout(exp_item.id.clone());
                    draw_compact_button_ex(
                        g,
                        t,
                        Rect::xywh(x + w - 92.0, *y + 8.0, 76.0, 24.0),
                        "重置位置",
                        false,
                        ctx.is_hov(&reset_act),
                        ctx.is_pre(&reset_act),
                        reset_act,
                        &mut drawer_hits,
                    );
                    g.line(
                        (x + 16.0, *y + 40.0),
                        (x + w - 16.0, *y + 40.0),
                        1.0,
                        t.row_divider.d2d(),
                    );

                    let mut cur = *y + 40.0;
                    let mut rem = total_rows;
                    let mut next_r = |rem: &mut usize| -> (Rect, bool) {
                        *rem -= 1;
                        let r = Rect::xywh(x, cur, w, rh);
                        cur += rh;
                        (r, *rem > 0)
                    };
                    let hits = &mut drawer_hits;

                    let (r, div) = next_r(&mut rem);
                    let cyc_act = Action::WidgetCycleTheme(exp_item.id.clone());
                    draw_action_row(
                        g,
                        t,
                        r,
                        "材质主题",
                        Some(&format!("当前：{}", wcfg.theme.label())),
                        "切换主题",
                        false,
                        ctx.is_hov(&cyc_act),
                        div,
                        cyc_act,
                        hits,
                    );

                    let (r, div) = next_r(&mut rem);
                    let top_act = Action::WidgetToggleTopmost(exp_item.id.clone());
                    draw_toggle_row_ex(
                        g,
                        t,
                        r,
                        "始终置顶于普通窗口之上",
                        Some("开启后实时折射底层打开窗口，绝不穿透显示壁纸"),
                        if wcfg.always_on_top { 1.0 } else { 0.0 },
                        ctx.is_hov(&top_act),
                        ctx.is_pre(&top_act),
                        0.0,
                        div,
                        top_act,
                        hits,
                    );

                    let (r, div) = next_r(&mut rem);
                    let auto_act = Action::WidgetToggleAutoStart(exp_item.id.clone());
                    draw_toggle_row_ex(
                        g,
                        t,
                        r,
                        "随主程序启动自动展开",
                        None,
                        if wcfg.auto_start { 1.0 } else { 0.0 },
                        ctx.is_hov(&auto_act),
                        ctx.is_pre(&auto_act),
                        0.0,
                        div,
                        auto_act,
                        hits,
                    );

                    let (r, div) = next_r(&mut rem);
                    let snap_act = Action::WidgetToggleGridSnap(exp_item.id.clone());
                    draw_toggle_row_ex(
                        g,
                        t,
                        r,
                        "16dp 桌面网格对齐与边缘磁吸",
                        None,
                        if wcfg.grid_snap { 1.0 } else { 0.0 },
                        ctx.is_hov(&snap_act),
                        ctx.is_pre(&snap_act),
                        0.0,
                        div,
                        snap_act,
                        hits,
                    );

                    if exp_item.has_city {
                        let (r, div) = next_r(&mut rem);
                        let city_sub = wcfg
                            .city
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("自动 IP 定位当前城市（点击手动指定）");
                        let city_act = Action::WidgetEditCity(exp_item.id.clone());
                        draw_action_row(
                            g,
                            t,
                            r,
                            "天气与日照城市",
                            Some(city_sub),
                            "修改城市",
                            false,
                            ctx.is_hov(&city_act),
                            div,
                            city_act,
                            hits,
                        );
                    }

                    if exp_item.has_compact_toggle {
                        let (r, div) = next_r(&mut rem);
                        let style_act = Action::WidgetToggleCompactStyle(exp_item.id.clone());
                        draw_toggle_row_ex(
                            g,
                            t,
                            r,
                            "紧凑方形卡片样式",
                            Some("在经典大卡/横条与 macOS 方形微件之间一键切换"),
                            if wcfg.compact_style { 1.0 } else { 0.0 },
                            ctx.is_hov(&style_act),
                            ctx.is_pre(&style_act),
                            0.0,
                            div,
                            style_act,
                            hits,
                        );
                    }

                    if exp_item.has_folder {
                        let (r, div) = next_r(&mut rem);
                        let folder_sub = wcfg
                            .folder_path
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("默认映射桌面 / 图片目录（点击选择）");
                        let pick_act = Action::WidgetPickFolder(exp_item.id.clone());
                        draw_action_row(
                            g,
                            t,
                            r,
                            "映射文件夹路径",
                            Some(folder_sub),
                            "选择目录",
                            false,
                            ctx.is_hov(&pick_act),
                            div,
                            pick_act,
                            hits,
                        );
                    }
                    if drawer_t < 0.99 {
                        g.pop();
                    }
                });
                if drawer_t > 0.7 {
                    hits.extend(drawer_hits);
                }
            }

            if anim_drawer_h > 0.5 {
                *y += anim_drawer_h + 16.0 * drawer_t;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_covers_all_24_builtin_widgets_with_unique_ids_and_icons() {
        let items = builtin_gallery_items();
        assert_eq!(items.len(), 24);
        let unique: std::collections::HashSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(unique.len(), 24);
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.gemini_chat" && i.icon == WidgetIconKind::GeminiChat));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.widget_stack" && i.icon == WidgetIconKind::WidgetStack));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.notifications" && i.icon == WidgetIconKind::Notifications));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.focus_timer" && i.icon == WidgetIconKind::FocusTimer));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.storage" && i.icon == WidgetIconKind::Storage));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.countdown" && i.icon == WidgetIconKind::Countdown));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.clipboard" && i.icon == WidgetIconKind::Clipboard));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.sticky_note" && i.icon == WidgetIconKind::StickyNote));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.app_launcher" && i.icon == WidgetIconKind::AppLauncher));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.weather" && i.has_city));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.sun_arc" && i.has_city));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.mac_dock" && i.icon == WidgetIconKind::MacDock));
        assert!(items
            .iter()
            .any(|i| i.id == "builtin.photos" && i.has_folder));
    }
}
