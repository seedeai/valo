//! The platform's installed fonts as valo's [`FontSource`].
//!
//! [`SystemFonts`] adapts a [`FontManager`], the platform's font lookup in Skia's shape,
//! to the two questions valo's font collection asks a source: the faces of a family, and
//! a face covering a character. The manager decides how the platform is asked (CoreText,
//! a directory scan, or a host across a boundary); this crate parses the answers into
//! [`Font`]s and picks the instance nearest the request with valo's [`match_style`], so
//! it builds anywhere `valo-text` does, wasm included.

use std::sync::Arc;

pub use valo_fontmgr::{self as fontmgr, Watch};

use valo_fontmgr::{FontData, FontManager, Slant, Style, Typeface};
use valo_text::{match_style, FaceSet, Font, FontAttrs, FontDemand, FontSource};

/// `SystemFonts` is a [`FontSource`] over the platform's font manager.
///
/// Returned [`Font`] values share their file's bytes. For automatic resolution during
/// paragraph building, add it to a [`valo_text::FontCollection`]; [`satisfy`] is for a
/// host that resolves demands out of band.
///
/// [`satisfy`]: SystemFonts::satisfy
pub struct SystemFonts {
    manager: Box<dyn FontManager>,
    /// The languages fallback prefers, BCP 47, most preferred first.
    locales: Vec<String>,
}

impl SystemFonts {
    /// `load` uses this platform's own font manager. It may block while the platform
    /// indexes its fonts, so load once and keep it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load() -> Self {
        Self::with_manager(valo_fontmgr::platform())
    }

    /// `with_manager` answers through `manager`, for a host that supplies its own.
    pub fn with_manager(manager: Box<dyn FontManager>) -> Self {
        SystemFonts {
            manager,
            locales: Vec::new(),
        }
    }

    /// `set_locales` tells character fallback which languages to prefer (BCP 47, most
    /// preferred first); none prefers whatever the platform does.
    pub fn set_locales(&mut self, locales: Vec<String>) {
        self.locales = locales;
    }

    /// `manager` is the platform lookup underneath, for questions valo does not ask.
    pub fn manager(&mut self) -> &mut dyn FontManager {
        &mut *self.manager
    }

    /// `face_count` is how many installed faces the platform reports.
    pub fn face_count(&self) -> usize {
        self.manager.face_count()
    }

    /// `system_family` is every weight of the platform's user-interface font for text at
    /// `size` points, one [`Font`] per weight the platform has; empty where the platform
    /// has no such notion. Registered under a name of the caller's, it stands in for
    /// "the system font".
    pub fn system_family(&mut self, size: f32) -> Vec<Font> {
        let mut parsed = ParsedFaces::default();
        let mut fonts: Vec<Font> = Vec::new();
        for weight in (100..=900).step_by(100) {
            let attrs = FontAttrs {
                weight,
                ..FontAttrs::default()
            };
            let Some(typeface) = self.manager.system_font(size, style_of(attrs)) else {
                continue;
            };
            let Some(font) = match_style(parsed.instances_of(&typeface), attrs) else {
                continue;
            };
            if !fonts.iter().any(|known| known.attrs() == font.attrs()) {
                fonts.push(font.clone());
            }
        }
        fonts
    }

    /// `satisfy` returns a face-set clone extended to answer a font demand, or `None`
    /// when no installed font answers any of it.
    pub fn satisfy(&mut self, faces: &FaceSet, demand: &FontDemand) -> Option<FaceSet> {
        faces.grown_by(self, demand)
    }
}

impl FontSource for SystemFonts {
    fn family(&mut self, name: &str) -> Vec<Font> {
        self.manager
            .family(name)
            .into_iter()
            .flat_map(fonts_of)
            .collect()
    }

    fn face_for_codepoint(&mut self, codepoint: char, attrs: FontAttrs) -> Option<Font> {
        let locales: Vec<&str> = self.locales.iter().map(String::as_str).collect();
        let typeface = self
            .manager
            .match_character(None, style_of(attrs), &locales, codepoint)?;
        match_instance(typeface, attrs).filter(|font| font.covers(codepoint))
    }
}

/// The instances of each face asked for so far, so a face answered again is parsed once:
/// a platform whose user-interface font is one variable file answers that file for every
/// weight.
#[derive(Default)]
struct ParsedFaces(Vec<ParsedFace>);

struct ParsedFace {
    data: FontData,
    index: u32,
    instances: Vec<Font>,
}

impl ParsedFaces {
    /// The instances of `typeface`, parsed the first time its face is asked for: the same
    /// face is the same data, as a font manager hands out a file it has read, at the same
    /// index.
    fn instances_of(&mut self, typeface: &Typeface) -> &[Font] {
        let (data, index) = (typeface.shared_data(), typeface.index());
        let known = self
            .0
            .iter()
            .position(|face| face.index == index && Arc::ptr_eq(&face.data, &data));
        let at = known.unwrap_or_else(|| {
            self.0.push(ParsedFace {
                instances: Font::instances_from_data(Arc::clone(&data), index),
                data,
                index,
            });
            self.0.len() - 1
        });
        &self.0[at].instances
    }
}

/// Every registrable instance of a typeface: one for a static face, one per named
/// instance of a variable one.
fn fonts_of(typeface: Typeface) -> Vec<Font> {
    Font::instances_from_data(typeface.shared_data(), typeface.index())
}

/// The instance of `typeface` that [`match_style`] picks for `attrs`: a variable face
/// answers with its instance nearest the request (a bold span's fallback arrives bold),
/// a static face with its one font.
fn match_instance(typeface: Typeface, attrs: FontAttrs) -> Option<Font> {
    let mut instances = fonts_of(typeface);
    let nearest = match_style(&instances, attrs)?;
    let index = instances.iter().position(|font| font == nearest)?;
    Some(instances.swap_remove(index))
}

fn style_of(attrs: FontAttrs) -> Style {
    Style {
        weight: attrs.weight,
        width: attrs.stretch,
        slant: if attrs.italic {
            Slant::Italic
        } else {
            Slant::Upright
        },
    }
}
