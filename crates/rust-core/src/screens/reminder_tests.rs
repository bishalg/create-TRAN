//! The reminder's scenarios (spec 027, spec 029): the notification control is native, gated by the
//! verdict and by the `notify_me` flag, and the flag given names the catalogue (REQ-PSH-008,
//! REQ-CFG-007).
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use super::model::{Given, Platform, Presence, Scenario, Then, When};
use super::{unique_elements, SCREENS};
use crate::flags::{find_flag, FlagType, FLAG_NOTIFY_ME};
use crate::permissions::PermissionId;
use std::collections::BTreeSet;

fn all_scenarios() -> impl Iterator<Item = &'static Scenario> {
    SCREENS.iter().flat_map(|screen| screen.scenarios)
}

// Verifies: REQ-PSH-008 REQ-PSH-012 — the notification control exists only natively, only beside a
// "not yet eligible" verdict (never because push is unavailable), and its priming and settings
// states are reached by a scenario that stages the `notifications` permission.
#[test]
fn the_notify_control_is_native_gated_by_the_verdict_and_its_states_are_reached() {
    use super::catalogue::state;
    let eligibility = SCREENS
        .iter()
        .find(|screen| screen.id == "eligibility")
        .unwrap();
    let presence = |id: &str| {
        let element = eligibility.elements.iter().find(|e| e.id == id).unwrap();
        assert_eq!(
            element.platforms,
            [Platform::Ios, Platform::Android],
            "{id}"
        );
        element.presence
    };
    assert_eq!(
        presence("notify-me-button"),
        Presence::When(state::NOT_YET_ELIGIBLE)
    );
    for id in ["notify-priming-continue", "notify-priming-dismiss"] {
        assert_eq!(presence(id), Presence::When(state::NOTIFY_PRIMING));
    }
    for id in ["notify-settings-note", "notify-open-settings"] {
        assert_eq!(presence(id), Presence::When(state::NOTIFY_SETTINGS_OFFERED));
    }
    assert!(unique_elements()
        .iter()
        .all(|e| e.presence != Presence::When(state::PUSH_UNAVAILABLE)));

    let staging: Vec<&Scenario> = all_scenarios()
        .filter(|s| s.when.contains(&When::Tap("notify-me-button")))
        .collect();
    assert_eq!(staging.len(), 2);
    for scenario in &staging {
        assert!(
            scenario.given.iter().any(|given| matches!(
                given,
                Given::Permission {
                    id: PermissionId::Notifications,
                    ..
                }
            )),
            "\"{}\" must stage push through the notifications permission",
            scenario.name
        );
        assert!(
            scenario.given.contains(&Given::Flag {
                id: FLAG_NOTIFY_ME,
                value: true
            }),
            "\"{}\" must switch the reminder on: it ships dark (REQ-CFG-007)",
            scenario.name
        );
    }
    let expected: BTreeSet<&str> = staging
        .iter()
        .flat_map(|s| s.then)
        .filter(|then| matches!(then, Then::Exists(_)))
        .map(|then| then.element())
        .collect();
    assert!(expected.contains("notify-priming-continue"));
    assert!(expected.contains("notify-settings-note"));
}

// Verifies: REQ-CFG-001 REQ-CFG-007 — a flag given names a declared boolean flag, and the reminder's
// scenarios are twins that differ only by the flag, so the flag alone decides the control.
#[test]
fn flag_givens_name_declared_booleans_and_the_reminder_twins_differ_only_by_the_flag() {
    for scenario in all_scenarios() {
        for given in scenario.given {
            if let Given::Flag { id, .. } = given {
                let flag =
                    find_flag(id).unwrap_or_else(|| panic!("\"{}\" names {id}", scenario.name));
                assert_eq!(flag.flag_type, FlagType::Boolean, "{id}");
            }
        }
    }
    let named = |name: &str| all_scenarios().find(|s| s.name == name).unwrap();
    let off = named("The reminder stays hidden until it is switched on");
    let on = named("The reminder shows once it is switched on");
    let without_flag = |s: &Scenario| -> Vec<Given> {
        s.given
            .iter()
            .copied()
            .filter(|g| !matches!(g, Given::Flag { .. }))
            .collect()
    };
    assert_eq!(without_flag(off), without_flag(on));
    assert_eq!(off.when, on.when);
    assert!(off.given.contains(&Given::Flag {
        id: FLAG_NOTIFY_ME,
        value: false
    }));
    assert!(on.given.contains(&Given::Flag {
        id: FLAG_NOTIFY_ME,
        value: true
    }));
    assert!(off.then.contains(&Then::Missing("notify-me-button")));
    assert!(on.then.contains(&Then::Exists("notify-me-button")));
    // Push is staged as available in both, so the flag is what hides the control.
    assert!(off.given.iter().any(|g| matches!(
        g,
        Given::Permission {
            id: PermissionId::Notifications,
            ..
        }
    )));
}
