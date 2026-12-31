//! The theme's tokens: `lointain_ui`'s look, shared with the site (`site/`). The views keep
//! reading them as `crate::look::…`; the tests that need Private Night (`private::night`) stay here.

pub use lointain_ui::{Edges, Look, ModeTone, Text, color, mix_oklab, wcag};

#[cfg(test)]
mod tests {
    use super::*;
    use lointain_core::theme::Theme;

    #[test]
    fn neutral_grey_default_renders_airy_neutral_without_shifting_other_palettes() {
        let air = Theme::default_theme();
        let grey = Look::new(&air, air.space_color(lointain_core::theme::DEFAULT_SPACE_HUE));
        // Neutral Grey washes to crisp light neutral (~#F3F3F2 solid, ~#F3F3F3 over light frost).
        let to_u8 = |v: f32| (rune::color::srgb_encode(v.clamp(0.0, 1.0)) * 255.0).round() as i32;
        assert!(
            (to_u8(grey.sidebar.r) - 243).abs() <= 2 && (to_u8(grey.sidebar.g) - 243).abs() <= 2 && (to_u8(grey.sidebar.b) - 243).abs() <= 2,
            "grey.frame sRGB = ({}, {}, {})",
            to_u8(grey.sidebar.r),
            to_u8(grey.sidebar.g),
            to_u8(grey.sidebar.b)
        );
        // Stone (#B8B3A8, warm taupe) keeps its original warm wash and is NOT lifted like neutral Grey.
        let stone = Look::new(&air, air.space_color(5));
        assert!(stone.wash.luminance() < grey.wash.luminance() - 0.15, "Stone stays warm/deeper than neutral Grey");
        // Blue (#8FB3E6), Pink (#E7A3B1), and Green (#8CCB9B) remain distinctly chromatic.
        for idx in [0usize, 1, 2] {
            let l = Look::new(&air, air.space_color(idx));
            let lab = l.sidebar.to_oklab();
            let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
            assert!(chroma > 0.02, "palette index {idx} must stay chromatic (got chroma {chroma:.4})");
        }
        // Dark theme extending Air never applies light wash normalization.
        let night = crate::private::night(&air);
        let nl = Look::new(&night, night.space_color(0));
        let (a, b) = (nl.wash.to_oklab(), nl.space.to_oklab());
        assert!((0..3).all(|i| (a[i] - b[i]).abs() < 0.01));
    }
}
