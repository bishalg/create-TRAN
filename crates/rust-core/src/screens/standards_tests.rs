//! Verification of standards alignment: WAI-ARIA roles, Core-AAM, APG patterns, and WCAG 2.2
//! target size minimums (ADR-0054, REQ-SCR-010, REQ-SCR-011).
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use super::catalogue::{OFFLINE_NOTICE, SKIP_LINK, VALIDATION_MESSAGE};
use super::model::{AriaRole, ElementKind, Platform, TouchClass, PLATFORM_MINIMUMS};
use super::unique_elements;

// Verifies: REQ-SCR-010
#[test]
fn every_element_declares_an_aria_role_and_offline_notice_is_status() {
    let elements = unique_elements();
    assert!(!elements.is_empty());

    for element in &elements {
        // Every element must have a recognized ARIA role.
        assert!(
            AriaRole::ALL.contains(&element.role),
            "`{}` has unlisted ARIA role {:?}",
            element.id,
            element.role
        );
    }

    // The offline notice must declare `status`, avoiding confusion with the ARIA `banner` landmark.
    assert_eq!(OFFLINE_NOTICE.kind, ElementKind::Banner);
    assert_eq!(OFFLINE_NOTICE.role, AriaRole::Status);
    assert_eq!(OFFLINE_NOTICE.apg_pattern, Some("alert"));

    // Skip link is an in-page navigation link.
    assert_eq!(SKIP_LINK.kind, ElementKind::Button);
    assert_eq!(SKIP_LINK.role, AriaRole::Link);
    assert_eq!(SKIP_LINK.apg_pattern, Some("link"));

    // Validation message declares alert role and alert APG pattern.
    assert_eq!(VALIDATION_MESSAGE.kind, ElementKind::LiveRegion);
    assert_eq!(VALIDATION_MESSAGE.role, AriaRole::Alert);
    assert_eq!(VALIDATION_MESSAGE.apg_pattern, Some("alert"));
}

// Verifies: REQ-SCR-010
#[test]
fn aria_roles_serialize_to_snake_case_and_all_variants_are_unique() {
    let roles: Vec<serde_json::Value> = AriaRole::ALL
        .iter()
        .map(|r| serde_json::to_value(r).unwrap())
        .collect();
    let names: Vec<&str> = AriaRole::ALL.iter().map(|r| r.as_str()).collect();
    assert_eq!(roles, names);
    assert_eq!(
        names,
        [
            "textbox",
            "button",
            "link",
            "status",
            "alert",
            "dialog",
            "radiogroup",
            "tablist",
            "progressbar",
            "generic",
        ]
    );

    for kind in ElementKind::ALL {
        let role = kind.default_role();
        assert!(AriaRole::ALL.contains(&role));
        let pattern = kind.default_pattern();
        match kind {
            ElementKind::Button => assert_eq!(pattern, Some("button")),
            ElementKind::Banner => assert_eq!(pattern, Some("alert")),
            ElementKind::Dialog => assert_eq!(pattern, Some("dialog")),
            ElementKind::Segmented => assert_eq!(pattern, Some("radio-group")),
            ElementKind::Progress => assert_eq!(pattern, Some("meter")),
            ElementKind::Field
            | ElementKind::Text
            | ElementKind::LiveRegion
            | ElementKind::Toast => {
                assert_eq!(pattern, None);
            }
        }
    }

    // Element builder methods with_role and with_pattern
    let modified = OFFLINE_NOTICE
        .with_role(AriaRole::Alert)
        .with_pattern("custom-pattern");
    assert_eq!(modified.role, AriaRole::Alert);
    assert_eq!(modified.apg_pattern, Some("custom-pattern"));
}

// Verifies: REQ-SCR-011
#[test]
fn touch_class_minimums_align_with_wcag_and_platform_standards() {
    let web = PLATFORM_MINIMUMS
        .iter()
        .find(|m| m.platform == Platform::Web)
        .expect("web platform minimums");
    let ios = PLATFORM_MINIMUMS
        .iter()
        .find(|m| m.platform == Platform::Ios)
        .expect("ios platform minimums");
    let android = PLATFORM_MINIMUMS
        .iter()
        .find(|m| m.platform == Platform::Android)
        .expect("android platform minimums");

    // Web control target size meets WCAG 2.2 SC 2.5.8 (Target Size Minimum: >= 24px)
    assert!(web.control >= 24, "web control must meet WCAG 2.2 SC 2.5.8");
    // Web primary action meets WCAG 2.2 SC 2.5.5 (Target Size Enhanced: >= 44px)
    assert!(
        web.primary_action >= 44,
        "web primary must meet WCAG 2.2 SC 2.5.5"
    );

    // iOS meets Apple Human Interface Guidelines minimum (44pt)
    assert!(ios.control >= 44, "ios control must meet Apple HIG 44pt");
    assert!(
        ios.primary_action >= 44,
        "ios primary must meet Apple HIG 44pt"
    );

    // Android meets Google Material Design 3 minimum (48dp)
    assert!(
        android.control >= 48,
        "android control must meet Material 3 48dp"
    );
    assert!(
        android.primary_action >= 48,
        "android primary must meet Material 3 48dp"
    );

    // Verify touch classes mapping
    assert_eq!(web.for_touch(TouchClass::Control), Some(24));
    assert_eq!(web.for_touch(TouchClass::Primary), Some(44));
    assert_eq!(web.for_touch(TouchClass::None), None);
}
