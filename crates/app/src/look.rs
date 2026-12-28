//! The theme's tokens: `lointain_ui`'s look, shared with the site (`site/`). The views keep
//! reading them as `crate::look::…`; the tests that need Private Night (`private::night`) stay here.

pub use lointain_ui::{Edges, Look, ModeTone, color, mix_oklab, wcag};

#[cfg(test)]
mod tests {
    use super::*;
    use super::wcag::{blend, wcag_contrast};
    use lointain_core::theme::Theme;

    #[test]
    fn query_command_and_danger_tones_keep_wcag_aa_on_light_and_dark() {
        let air = Theme::default_theme();
        // Test against the REAL Private Night theme used in private browsing, plus a 1-colour
        // custom theme to prove tones never collapse when spaces[] has a single colour.
        let night = crate::private::night(&air);
        let mut single_red = air.clone();
        single_red.spaces = vec!["#E04040".into()];

        for (label, theme) in [("air", &air), ("private-night", &night), ("single-space-colour", &single_red)] {
            let l = Look::new(theme, theme.space_color(0));
            let qt = l.query_tone();
            let ct = l.command_tone();
            let dt = l.danger_tone();
            for (name, tone) in [("query", qt), ("command", ct), ("danger", dt)] {
                let cr_surface = wcag_contrast(tone.ink, l.card);
                let pill_bg = blend(tone.fill, l.card);
                let cr_pill = wcag_contrast(tone.ink, pill_bg);
                let row_bg = blend(tone.row_fill, l.card);
                let cr_sub = wcag_contrast(l.muted_foreground, row_bg);
                assert!(cr_surface >= 4.5, "{label}/{name}: ink vs surface contrast {cr_surface:.2} < 4.5");
                assert!(cr_pill >= 4.5, "{label}/{name}: ink vs pill fill contrast {cr_pill:.2} < 4.5");
                assert!(cr_sub >= 4.5, "{label}/{name}: muted subtitle on selected row contrast {cr_sub:.2} < 4.5");
            }
            // Also verify muted text on Back button fill and footer fill meets >= 4.5:1.
            let back_bg = blend(l.foreground.alpha(0.06), l.card);
            let foot_bg = blend(l.foreground.alpha(0.035), l.card);
            assert!(wcag_contrast(l.muted_foreground, back_bg) >= 4.5, "{label}: Back button contrast < 4.5");
            assert!(wcag_contrast(l.muted_foreground, foot_bg) >= 4.5, "{label}: Footer hint contrast < 4.5");
            // All three modes must be visually distinct hues (pairwise OKLab chroma distance).
            let lab = |t: ModeTone| t.ink.to_oklab();
            let dist = |a: [f32; 4], b: [f32; 4]| ((a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
            let (q, c, d) = (lab(qt), lab(ct), lab(dt));
            assert!(dist(q, c) > 0.08, "{label}: query vs command hues too close ({:.3})", dist(q, c));
            assert!(dist(q, d) > 0.08, "{label}: query vs danger hues too close ({:.3})", dist(q, d));
            assert!(dist(c, d) > 0.08, "{label}: command vs danger hues too close ({:.3})", dist(c, d));
        }
    }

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
