//! The screen contract (ADR-0038, spec 021): what each screen is for, which elements it must offer
//! and the scenarios that prove it, declared once and generated to every platform by
//! `pnpm tokens:sync`. It says what and why; the platforms decide how it looks.
//!
//! Verifies: REQ-SCR-001 REQ-SCR-003 REQ-SCR-004

mod catalogue;
mod model;
mod scenarios;

pub use catalogue::{state, SCREENS, UNREACHED_STATES};
pub use model::{
    Arg, AriaRole, Element, ElementKind, Given, Platform, PlatformMinimum, Presence, Scenario,
    Screen, ScreensJsonSnapshot, SessionKind, TextScale, Then, TouchClass, UnreachedState, When,
    PLATFORM_MINIMUMS, SCENARIO_BOUND_MS,
};

/// The whole contract as one serializable value; the codegen renders it for every platform.
pub fn screens_json_snapshot() -> ScreensJsonSnapshot {
    ScreensJsonSnapshot {
        screens: &SCREENS,
        platform_minimums: &PLATFORM_MINIMUMS,
        scenario_bound_ms: SCENARIO_BOUND_MS,
        unreached_states: &UNREACHED_STATES,
    }
}

/// Every distinct element, in first-declared order (a shared element appears once).
pub fn unique_elements() -> Vec<Element> {
    let mut out: Vec<Element> = Vec::new();
    for element in SCREENS.iter().flat_map(|screen| screen.elements) {
        if !out.iter().any(|seen| seen.id == element.id) {
            out.push(*element);
        }
    }
    out
}

/// The platforms that run `scenario` (REQ-SCR-008): those that offer every element it names and
/// can stage every given. A scenario about a native-only control is never rendered for the web.
pub fn scenario_platforms(scenario: &Scenario) -> Vec<Platform> {
    let elements = unique_elements();
    let named: Vec<&str> = scenario
        .when
        .iter()
        .filter_map(|step| step.element())
        .chain(scenario.then.iter().map(|then| then.element()))
        .collect();
    Platform::ALL
        .into_iter()
        .filter(|platform| {
            scenario
                .given
                .iter()
                .all(|given| given.platforms().contains(platform))
                && named.iter().all(|id| {
                    elements
                        .iter()
                        .any(|element| element.id == *id && element.is_on(*platform))
                })
        })
        .collect()
}

/// The minimums of one platform.
pub fn platform_minimum(platform: Platform) -> PlatformMinimum {
    match platform {
        Platform::Web => PLATFORM_MINIMUMS[0],
        Platform::Ios => PLATFORM_MINIMUMS[1],
        Platform::Android => PLATFORM_MINIMUMS[2],
    }
}

#[cfg(test)]
mod reminder_tests;
#[cfg(test)]
mod standards_tests;
#[cfg(test)]
mod tests;
