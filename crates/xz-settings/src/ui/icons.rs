use iced::{
    widget::{svg, Svg},
    Color, Length, Theme,
};

// Crisp 16x16 minimal stroke SVG icons replacing numeric 01-06 sidebar tags
const SVG_GEAR: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="2.2"/><path d="M8 1.6v1.3M8 13.1v1.3M3.5 3.5l.9.9M11.6 11.6l.9.9M1.6 8h1.3M13.1 8h1.3M3.5 12.5l.9-.9M11.6 4.4l.9-.9"/></svg>"#;

const SVG_BRUSH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M12.8 2.2l1 1L6.6 10.4l-1.4.4.4-1.4z"/><path d="M4.6 10.6c-1.4.2-2.2 1.1-2.2 2.2 0 .6-.4 1-.9 1.2.8.4 2.1.4 3.2-.3.8-.5 1.1-1.3.9-2.1"/></svg>"#;

const SVG_GAUGE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M2.6 11.8a6 6 0 1 1 10.8 0"/><path d="M8 8.5l2.7-2.7"/><circle cx="8" cy="9" r="1"/></svg>"#;

const SVG_PLUGIN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M6 2.5v2H3.5v3h1.6a1.4 1.4 0 0 1 0 2.8H3.5v3.2h3v-1.6a1.4 1.4 0 0 1 2.8 0v1.6h3.2V10.3h-1.6a1.4 1.4 0 0 1 0-2.8h1.6v-3H10v-2a1.4 1.4 0 0 0-4 0z"/></svg>"#;

const SVG_MONITOR: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><rect x="1.8" y="2.6" width="12.4" height="8.4" rx="1.6"/><path d="M5.5 13.5h5M8 11v2.5"/></svg>"#;

const SVG_INFO: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="6"/><path d="M8 7.2v3.6M8 4.9h.01"/></svg>"#;

const SVG_MEMORY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="3.5" width="9" height="9" rx="1.5"/><path d="M6 1.6v1.9M10 1.6v1.9M6 12.5v1.9M10 12.5v1.9M1.6 6h1.9M1.6 10h1.9M12.5 6h1.9M12.5 10h1.9"/></svg>"#;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavIcon {
    General,
    Personalization,
    Performance,
    Plugins,
    Display,
    About,
    Memory,
}

impl NavIcon {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::General => SVG_GEAR,
            Self::Personalization => SVG_BRUSH,
            Self::Performance => SVG_GAUGE,
            Self::Plugins => SVG_PLUGIN,
            Self::Display => SVG_MONITOR,
            Self::About => SVG_INFO,
            Self::Memory => SVG_MEMORY,
        }
    }

    pub fn view<'a>(self, color: Color, size: f32) -> Svg<'a, Theme> {
        svg(svg::Handle::from_memory(self.bytes()))
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .style(move |_, _| svg::Style { color: Some(color) })
    }
}
