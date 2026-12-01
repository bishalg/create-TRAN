//! W3C Design Tokens Community Group (DTCG 2025.10) export and Resolver module (ADR-0054, REQ-GEN-006).

use rust_core::tokens::TokensJsonSnapshot;
use serde_json::{json, Value};

fn dimension(val: &str) -> Value {
    json!({
        "$value": val,
        "$type": "dimension"
    })
}

fn dimension_with_desc(val: &str, desc: &str) -> Value {
    json!({
        "$value": val,
        "$type": "dimension",
        "$description": desc
    })
}

fn duration(val: &str) -> Value {
    json!({
        "$value": val,
        "$type": "duration"
    })
}

fn color(val: &str) -> Value {
    json!({
        "$value": val,
        "$type": "color"
    })
}

fn font_family(val: &str) -> Value {
    json!({
        "$value": val,
        "$type": "fontFamily"
    })
}

fn font_weight(val: u16) -> Value {
    json!({
        "$value": val,
        "$type": "fontWeight"
    })
}

fn number_val(val: &str) -> Value {
    json!({
        "$value": val,
        "$type": "number"
    })
}

pub fn render_tokens_dtcg(snapshot: &TokensJsonSnapshot) -> String {
    let typo = &snapshot.typography;
    let spacing = &snapshot.spacing;
    let radii = &snapshot.radii;
    let motion = &snapshot.motion;

    let mut themes_obj = serde_json::Map::new();
    for theme in &snapshot.themes {
        let palette = &theme.palette;
        let glass = &theme.glass;

        let theme_val = json!({
            "colorScheme": {
                "$value": serde_json::to_value(theme.color_scheme).unwrap_or(json!("light")),
                "$type": "string"
            },
            "palette": {
                "primary": color(&palette.primary),
                "action": color(&palette.action),
                "onAction": color(&palette.onAction),
                "primaryGlow": color(&palette.primaryGlow),
                "accent": color(&palette.accent),
                "success": color(&palette.success),
                "warning": color(&palette.warning),
                "danger": color(&palette.danger),
                "surface": color(&palette.surface),
                "background": color(&palette.background),
                "eligibility": {
                    "canVote": color(&palette.eligibility.canVote),
                    "cannotVote": color(&palette.eligibility.cannotVote),
                    "neutral": color(&palette.eligibility.neutral)
                },
                "text": {
                    "primary": color(&palette.text.primary),
                    "secondary": color(&palette.text.secondary),
                    "muted": color(&palette.text.muted)
                }
            },
            "glass": {
                "background": {
                    "subtle": color(&glass.background.subtle),
                    "standard": color(&glass.background.standard),
                    "prominent": color(&glass.background.prominent),
                    "dark": color(&glass.background.dark)
                },
                "border": {
                    "subtle": color(&glass.border.subtle),
                    "standard": color(&glass.border.standard),
                    "highlight": color(&glass.border.highlight)
                },
                "blur": {
                    "sm": dimension(&glass.blur.sm),
                    "md": dimension(&glass.blur.md),
                    "lg": dimension(&glass.blur.lg),
                    "xl": dimension(&glass.blur.xl)
                },
                "shadow": {
                    "ambient": { "$value": &glass.shadow.ambient, "$type": "string" },
                    "raised": { "$value": &glass.shadow.raised, "$type": "string" },
                    "insetGlow": { "$value": &glass.shadow.inset_glow, "$type": "string" }
                }
            }
        });
        themes_obj.insert(theme.mode.clone(), theme_val);
    }

    let root = json!({
        "$schema": "https://design-tokens.github.io/community-group/format/2025.10/",
        "typography": {
            "fontFamilySans": font_family(&typo.font_family_sans),
            "fontSizeSm": dimension(&typo.font_size_sm),
            "fontSizeMd": dimension(&typo.font_size_md),
            "fontSizeLg": dimension(&typo.font_size_lg),
            "fontSizeXl": dimension(&typo.font_size_xl),
            "fontSizeDisplay": dimension(&typo.font_size_display),
            "lineHeightDisplay": number_val(&typo.line_height_display),
            "fontSizeTitle": dimension(&typo.font_size_title),
            "lineHeightTitle": number_val(&typo.line_height_title),
            "fontSizeBody": dimension(&typo.font_size_body),
            "lineHeightBody": number_val(&typo.line_height_body),
            "fontSizeCaption": dimension(&typo.font_size_caption),
            "lineHeightCaption": number_val(&typo.line_height_caption),
            "fontWeightNormal": font_weight(typo.font_weight_normal),
            "fontWeightSemibold": font_weight(typo.font_weight_semibold),
            "fontWeightBold": font_weight(typo.font_weight_bold),
            "lineHeightTight": number_val(&typo.line_height_tight),
            "lineHeightNormal": number_val(&typo.line_height_normal),
            "shellMaxWidth": dimension(&typo.shell_max_width),
            "breakpointNarrow": dimension(&typo.breakpoint_narrow)
        },
        "spacing": {
            "xxs": dimension(&spacing.xxs),
            "xs": dimension(&spacing.xs),
            "sm": dimension(&spacing.sm),
            "base": dimension(&spacing.base),
            "md": dimension(&spacing.md),
            "lg": dimension(&spacing.lg),
            "xl": dimension(&spacing.xl),
            "2xl": dimension(&spacing.two_xl),
            "touch": dimension_with_desc(&spacing.touch, "Minimum touch target (44 CSS px), citing WCAG 2.2 SC 2.5.5"),
            "nudge": dimension(&spacing.nudge)
        },
        "radii": {
            "sm": dimension(&radii.sm),
            "md": dimension(&radii.md),
            "lg": dimension(&radii.lg),
            "pill": dimension(&radii.pill),
            "borderWidth": dimension(&radii.border_width),
            "outlineWidth": dimension(&radii.outline_width)
        },
        "motion": {
            "fast": duration(&motion.fast),
            "base": duration(&motion.base)
        },
        "defaultTheme": {
            "$value": &snapshot.default_theme,
            "$type": "string"
        },
        "themes": Value::Object(themes_obj)
    });

    let formatted = serde_json::to_string_pretty(&root).expect("dtcg tokens are plain data");
    format!("{formatted}\n")
}

fn resolve_field(modes: &[&str], path: &str) -> Value {
    let mut map = serde_json::Map::new();
    for mode in modes {
        map.insert(
            (*mode).to_string(),
            json!(format!("{{themes.{mode}.{path}}}")),
        );
    }
    Value::Object(map)
}

pub fn render_tokens_resolver(snapshot: &TokensJsonSnapshot) -> String {
    let modes: Vec<&str> = snapshot.themes.iter().map(|t| t.mode.as_str()).collect();

    let resolver = json!({
        "$schema": "https://design-tokens.github.io/community-group/resolver/2025.10/",
        "name": "TRAN Theme Tokens Resolver",
        "version": "2025.10",
        "description": "Multi-mode resolution mapping for TRAN design tokens themes (ADR-0054, REQ-GEN-006)",
        "contexts": {
            "mode": {
                "default": snapshot.default_theme,
                "values": modes
            }
        },
        "resolution": {
            "palette": {
                "primary": resolve_field(&modes, "palette.primary"),
                "action": resolve_field(&modes, "palette.action"),
                "onAction": resolve_field(&modes, "palette.onAction"),
                "primaryGlow": resolve_field(&modes, "palette.primaryGlow"),
                "accent": resolve_field(&modes, "palette.accent"),
                "success": resolve_field(&modes, "palette.success"),
                "warning": resolve_field(&modes, "palette.warning"),
                "danger": resolve_field(&modes, "palette.danger"),
                "surface": resolve_field(&modes, "palette.surface"),
                "background": resolve_field(&modes, "palette.background"),
                "eligibility": {
                    "canVote": resolve_field(&modes, "palette.eligibility.canVote"),
                    "cannotVote": resolve_field(&modes, "palette.eligibility.cannotVote"),
                    "neutral": resolve_field(&modes, "palette.eligibility.neutral")
                },
                "text": {
                    "primary": resolve_field(&modes, "palette.text.primary"),
                    "secondary": resolve_field(&modes, "palette.text.secondary"),
                    "muted": resolve_field(&modes, "palette.text.muted")
                }
            }
        }
    });

    let formatted = serde_json::to_string_pretty(&resolver).expect("resolver is plain data");
    format!("{formatted}\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_core::tokens_json_snapshot;

    // Verifies: REQ-GEN-006
    #[test]
    fn renders_dtcg_format_tokens_and_resolver() {
        let snapshot = tokens_json_snapshot();
        let dtcg_json = render_tokens_dtcg(&snapshot);
        let parsed_dtcg: Value = serde_json::from_str(&dtcg_json).expect("valid json");

        assert_eq!(
            parsed_dtcg["$schema"],
            "https://design-tokens.github.io/community-group/format/2025.10/"
        );
        assert_eq!(parsed_dtcg["spacing"]["touch"]["$type"], "dimension");
        assert_eq!(
            parsed_dtcg["typography"]["fontFamilySans"]["$type"],
            "fontFamily"
        );
        assert_eq!(parsed_dtcg["motion"]["fast"]["$type"], "duration");
        assert_eq!(
            parsed_dtcg["themes"]["dark"]["palette"]["primary"]["$type"],
            "color"
        );

        let resolver_json = render_tokens_resolver(&snapshot);
        let parsed_resolver: Value = serde_json::from_str(&resolver_json).expect("valid json");

        assert_eq!(
            parsed_resolver["$schema"],
            "https://design-tokens.github.io/community-group/resolver/2025.10/"
        );
        assert_eq!(parsed_resolver["contexts"]["mode"]["default"], "dark");
        assert!(parsed_resolver["resolution"]["palette"]["action"]["light"]
            .as_str()
            .unwrap()
            .contains("palette.action"));
        assert!(parsed_resolver["resolution"]["palette"]["accent"]["dark"]
            .as_str()
            .unwrap()
            .contains("palette.accent"));
        assert!(
            parsed_resolver["resolution"]["palette"]["text"]["primary"]["sepia"]
                .as_str()
                .unwrap()
                .contains("palette.text.primary")
        );
        assert!(
            parsed_resolver["resolution"]["palette"]["eligibility"]["canVote"]["black"]
                .as_str()
                .unwrap()
                .contains("palette.eligibility.canVote")
        );
    }
}
