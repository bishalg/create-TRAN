# 021 Screen contract

Scope: one declarative description, in `crates/rust-core`, of what every screen is for, which elements it must offer,
how it behaves and which non-functional rules it meets, generated to the web (`apps/web`), iOS (`apps/ios`) and
Android (`apps/android`) and proven on each by the same scenarios. The contract says **what** and **why**; the
platforms decide **how it looks**. Builds on [005](005-native-apps.md) (native parity and accessibility),
[006](006-navigation-auth-flow.md) (destinations), [008](008-localization.md) (label keys), [011](011-error-feedback.md)
and [018](018-loading-and-offline.md) (presentation and timing policy), [013](013-codegen.md) (generated files are
snapshots). Rationale: [ADR-0038](../adr/0038-screen-contract.md).

Vocabulary used below:

- A **screen** is one destination's user-facing surface: `splash`, `auth_welcome`, `eligibility` (the voter
  dashboard) and `auditor`.
- An **element** is a named part of a screen a person or a test can address: a field, a button, a text, a live
  region, a banner, a toast, a dialog, a segmented control. Its **id** is kebab-case (`check-button`) and is the one
  name used by `data-testid`, `accessibilityIdentifier` and `testTag`.
- A **scenario** is an executable acceptance criterion: a _given_ state, _when_ steps and _then_ expectations, each
  drawn from a closed verb set, bounded by a time limit and citing the requirements it proves.
- The **platform minimums** are the per-platform numbers an element's touch class resolves to (44 pt on iOS, 48 dp on
  Android, 24 CSS px on the web with 44 px for the primary action).

### REQ-SCR-001 [verified] The screen contract is one Rust module

`crates/rust-core/src/screens.rs` (with `screens/`) MUST define every screen (`id`, its `AppDestination`, an `intent` locale key) and its
elements (`id`, semantic `kind`, `label` locale key, `touch` class: `control`, `primary` or `none`, `presence`: always
or only in a named state). An id names one element: a shared element (sign out) is declared once and listed on each
screen. Intent keys are `screen.<camelCaseScreenId>.intent` (camelCase, per [008](008-localization.md)).
Unit tests MUST reject duplicate or non-kebab-case ids, an element whose label key is missing from any locale, and a
screen whose destination no `AppDestination` variant names. The dead-key guard MUST count intent and label keys as
used. `pnpm tokens:sync` MUST emit the contract to `packages/core-ts/src/generated/screens.ts`, iOS
`Generated/ScreenContract.swift` and Android `generated/ScreenContract.kt`; `cargo test` MUST fail while any copy is
stale (ADR-0030).
**Verified by:** `crates/rust-core/src/screens/tests.rs`, `crates/tran-tokens-codegen/src/locales.rs` and
`generate.rs` (a missing contract key fails the run), `crates/tran-tokens-codegen/src/screens_ts.rs` and
`screens_native.rs`, `crates/tran-tokens-codegen/tests/generated_files.rs`, `packages/core-ts/tests/i18n-guards.test.ts`.

### REQ-SCR-002 [verified] Every platform addresses elements by the generated id

Each platform MUST expose every element whose presence is `always` under its contract id, and every element with a
conditional presence whenever its state holds, through `data-testid` (web), `accessibilityIdentifier` (iOS) and
`testTag` (Android), referencing the generated constant and never a string literal. A guard test MUST fail on a
literal element id in feature code or tests, on an id a platform uses that the contract does not declare, and on an
always-present element a platform never references.
**Verified by:** `packages/core-ts/tests/screen-ids.test.ts` (scans `apps/web/src`, `apps/ios`, `apps/android` and
`e2e/`; Maestro YAML stays literal and is checked against the contract). Always-present elements a platform does not
implement yet are listed there with a reason (`KNOWN_GAPS`), and the guard fails once a gap is closed.

### REQ-SCR-003 [verified] The contract never describes presentation

An element kind MUST be semantic (`field`, `button`, `text`, `live_region`, `banner`, `toast`, `dialog`,
`segmented`, `progress`). The contract MUST NOT carry colour, size, spacing, typography, order or layout; a test over
the generated JSON MUST fail if any key named like one appears. Presentation stays with design tokens
([ADR-0005](../adr/0005-generated-design-tokens.md)) and each platform's atoms ([ADR-0022](../adr/0022-native-atoms.md)).
**Verified by:** `crates/rust-core/src/screens/tests.rs` (`the_contract_never_describes_presentation`).

### REQ-SCR-004 [verified] Acceptance criteria are scenario data with a closed verb set

Scenarios MUST live beside their screen in `screens.rs` (`screens/scenarios.rs`). _Given_ MUST be drawn from: stored session, API reachable or
unreachable, locale, theme, largest text scale, reduced motion, a permission's status (native only, REQ-PRV-004). _When_ MUST be drawn from: `tap`, `type`, `select`,
`press_key`, `go_offline`, `go_online`. _Then_ MUST be drawn from: `exists`, `missing`, `text_is` (a locale key with
arguments, resolved per locale), `has_focus`, `announced` (the live region's text), `count`. Every scenario MUST cite
at least one requirement id and MUST carry `within_ms`, defaulting to the indicator delay plus `SERVER_DEADLINE_MS`
and never exceeding it. A test MUST pin the verb list so that adding a verb changes a named snapshot and the ADR.
**Verified by:** `crates/rust-core/src/screens/tests.rs` (citations resolve, bounds hold, verb snapshot
`the_verb_set_is_closed`, expected messages resolve with their arguments, eligibility verdicts agree with the rules).

### REQ-SCR-005 [verified] Scenarios render to Gherkin and to machine-readable JSON

`pnpm tokens:sync` MUST render every scenario to `e2e/features/screens/<screen>.feature` with `@REQ-…` tags and a
header naming the generator, to `packages/core-ts/src/generated/screens.ts` (typed scenario data for Playwright) and
to a JSON resource each native test bundle loads (`apps/ios/Tests/.../Resources/screens.json`,
`apps/android/app/src/androidTest/assets/screens.json`). Hand-editing a rendered file MUST fail `cargo test`.
`pnpm spec:check` MUST accept the generated Gherkin as the citing test for the requirements it tags.
The phrasing is one fixed sentence per verb, with every id, key and value quoted (the table at the top of
`screens_gherkin.rs`); `screens.json` gives every step as one flat object with a `verb` (the comment at the top of
`screens_json.rs`). Only `e2e/features/screens/` is generated: stale-file pruning never touches a hand-written feature.
**Verified by:** `crates/tran-tokens-codegen/src/screens_gherkin.rs` (`every_verb_has_one_phrasing`,
`a_feature_carries_its_header_tags_and_steps`), `screens_json.rs` (`steps_are_flat_objects`,
`the_catalogue_carries_every_screen_element_and_scenario`), `files.rs`
(`finds_only_unwritten_generated_files_and_removes_emptied_folders`), `crates/rust-core/src/screens/tests.rs`
(`scenario_names_are_unique_and_quotable`), `crates/tran-tokens-codegen/tests/generated_files.rs`,
`tooling/spec-check/spec-check.test.mjs` (`isCitingSource` counts `e2e/features/screens/*.feature`).

### REQ-SCR-006 [verified] One scenario interpreter per platform runs every scenario

Playwright step definitions bound to the generated Gherkin, an XCUITest case and a Compose instrumentation case MUST
each execute every scenario by interpreting its verbs over element ids, with no per-scenario code. A failing step MUST
report the scenario name, the step and the element. Each interpreter MUST resolve `text_is` through the shared
dictionaries for the scenario's locale ([008](008-localization.md)), never through hard-coded copy.
**Verified by:** `e2e/steps/screens.steps.ts`, `ScreenContractUITests.swift`, `ScreenContractTest.kt`, each citing
the scenario tags it runs. Web: `e2e/steps/screens.steps.ts` runs every scenario of `e2e/features/screens/*.feature`
under `pnpm test:e2e`, finds each scenario's data in the generated `SCREENS` by its title, resolves keys with `t()` and
fails with "scenario › step › element". iOS: `apps/ios/Tests/TranVotingDemoUITests/ScreenContractUITests.swift` adds
one XCUITest method per scenario of the bundled `screens.json` at run time (`test_<scenario name>`), launches the app
with debug-only presets for the givens (`-TranSession`, `-TranApiBaseUrl`, `-AppleLanguages`, `-TranTheme`,
`-UIPreferredContentSizeCategoryName`) and resolves keys through the String Catalogs compiled into the test bundle
(`ScreenCatalogue.swift`, `ContractScreenDriver.swift`). Android:
`apps/android/app/src/androidTest/kotlin/com/tran/voting/ui/ScreenContractTest.kt` is parameterized by scenario name
over the assets' `screens.json`, composes the app's `NavigationCoordinator` in the given state and resolves keys
through the generated string resources (`ScreenCatalogue.kt`, `ContractScreenDriver.kt`). Arguments are passed
positionally, so `every_expected_message_resolves_with_its_arguments` (`crates/rust-core/src/screens/tests.rs`) pins
them to the template's placeholder order; `packages/core-ts/tests/screen-ids.test.ts` keeps each native interpreter's
`// Verifies:` header equal to the requirements the scenarios cite. A verb a platform cannot stage (`reduced_motion`,
`go_offline`, `go_online`, `api_reachable` with no API running) skips the scenario with the reason; no scenario uses
one today.

### REQ-SCR-007 [verified] Non-functional rules come from the element's declaration

The platform minimums MUST be one Rust table (`PLATFORM_MINIMUMS`) emitted with the contract. For every element of
touch class `control` each interpreter MUST assert the platform minimum; for every `live_region` it MUST assert the
platform's announcement mechanism (`role="status"`, `.updatesFrequently` or announcement, `LiveRegionMode.Polite`);
for a scenario given the largest text scale it MUST assert every always-present element stays reachable. Numbers MUST
NOT appear in platform test code.
**Verified by:** the three interpreters (REQ-SCR-006) and `crates/rust-core/src/screens/tests.rs`
(`platform_minimums_are_one_table`, the Rust half). Web part done in `e2e/steps/screens.steps.ts`: every `control`
and `primary` element a scenario taps, types into, selects in or expects to exist meets `PLATFORM_MINIMUMS.web` on
both axes; every `live_region` it reads has `role="status"`, `alert`, `log` or `aria-live`; the largest text scale
halves the CSS viewport (200% zoom) and every always-present element must then be visible and within the width.
iOS (`ContractScreenDriver.swift`): the same elements meet `ScreenContract.Minimums` by frame, rounded to device
pixels; every live region it reads carries `.updatesFrequently` (read from the element snapshot); at
`UICTContentSizeCategoryAccessibilityXXXL` every always-present element is scrolled to, hittable and inside the
window, and so is every option of a segmented control. Android (`ContractScreenDriver.kt`): the same by
`touchBoundsInRoot`, `LiveRegionMode.Polite`, and at font scale 2.0 every always-present element is scrolled to,
displayed and inside the root's width. A select step also sizes the option it taps. Breaking the verdict's live
region fails every scenario that reads it, naming the scenario, step and element.

### REQ-SCR-008 [verified] A conformance manifest is checked against the contract

Each platform's UI suite MUST write, per screen and reachable state, the accessibility tree it presents (id, role,
accessible name, frame) to a local, gitignored manifest. `pnpm screens:check` MUST compare every manifest found with
the contract and fail when a required element is absent, carries another role or name than the contract's kind and
label resolve to, is below its touch minimum, or when an interactive element is present that the contract does not
declare. The checker MUST report every difference in one run.
An element one platform offers alone MUST say so in the catalogue (`Element::only`, with the reason beside it: the
web's skip link, language picker and check-mode switch), and a scenario runs only on the platforms that offer every element it names and can stage every given
(`scenario_platforms`; `screens.json` lists them per scenario, and the web's Gherkin leaves the others out: the native
location scenarios, REQ-PRV-007), and a state no scenario reaches yet MUST be listed in
`UNREACHED_STATES` with the reason (the toast); the checker reports such a state instead of failing "never observed",
and a Rust test fails once a scenario reaches it. An element that carries changing content (a text, a live region)
is named by its label and reads its content after it ("Result", then the verdict).
**Verified by:** `tooling/screens-check/screens-check.test.mjs` with staged manifests (a passing one per platform, each
failure class, the screen-detection rule, "no manifest"), `crates/rust-core/src/screens/tests.rs`
(`platform_scoped_elements_name_their_platforms`, `unreached_states_are_real_and_still_unreached`),
`crates/tran-tokens-codegen/src/screens_json.rs`, and the real suites writing `e2e/conformance/<platform>.json`:
`e2e/support/conformance.ts` (from `e2e/steps/screens.steps.ts`, `pnpm test:e2e`, checked in `pnpm test:all` and
the CI `e2e` job), `apps/ios/Tests/TranVotingDemoUITests/ConformanceManifest.swift` and
`apps/android/app/src/androidTest/kotlin/com/tran/voting/ui/ConformanceManifest.kt` (from the interpreters, checked
after each nightly native job, [009](009-native-tests-in-ci.md)). How each manifest is written:
`e2e/conformance/README.md`.

### REQ-SCR-009 [verified] A journey is written once

A hand-written UI journey (XCUITest, Compose test, Maestro flow or Playwright step) that a scenario covers MUST be
removed in the change that adds the scenario; what remains MUST be behaviour the verb set cannot express, named as
such in `docs/TESTING.md`. New user-visible behaviour MUST start as a scenario in `screens.rs`.
**Verified by:** review, and `docs/TESTING.md` "Hand-written suites that remain" listing every remaining
hand-written suite with its reason. The Playwright journeys the scenarios cover are gone from `e2e/features/` (device
verdicts, the non-numeric age, an unreachable API, the announced verdict, launch and role branching, sign-out confirm
and cancel). `VotingUITests.swift` keeps only the accessibility audit, the held server check and the fallback caption;
`VotingHomeAccessibilityTest.kt` only labels and roles, contrast and the fallback caption; the Maestro journeys
(navigation, offline eligibility, theme) are replaced by one launch smoke of the installed app,
`e2e/maestro/flows/launch-smoke.yaml`.

### REQ-SCR-010 [verified] Screen elements declare their WAI-ARIA role and APG pattern

Every element in `rust-core` MUST declare its WAI-ARIA role (`AriaRole`) and optional APG pattern reference
(`apg_pattern`), mapping to native accessibility APIs via W3C Core Accessibility API Mappings (Core-AAM 1.2).
An in-page status notice (the offline notice) MUST declare `status` (or `alert`), not the ARIA `banner` landmark.
Conformance checks in `tooling/screens-check/` MUST validate platform roles against Core-AAM platform mappings.
**Verified by:** `crates/rust-core/src/screens/standards_tests.rs`, `tooling/screens-check/screens-check.test.mjs`.

### REQ-SCR-011 [verified] Platform minimums cite WCAG 2.2 target sizes

The touch class minimums in `crates/rust-core/src/screens` MUST normatively cite WCAG 2.2 Success Criterion 2.5.8
(Target Size Minimum, 24 CSS px) and Success Criterion 2.5.5 (Target Size Enhanced, 44 CSS px), alongside Apple HIG
(44 pt) and Google Material Design 3 (48 dp).
**Verified by:** `crates/rust-core/src/screens/standards_tests.rs`.

### REQ-SCR-012 [verified] JSON Schema validation for screens.json

`crates/tran-tokens-codegen` MUST emit a standard JSON Schema (Draft 2020-12) for `screens.json` at
`packages/core-ts/src/generated/screens.schema.json`. The schema MUST define and validate all elements, ARIA roles, APG
patterns, touch classes, platforms, and scenarios. CI and agents MUST be able to validate `screens.json` without
requiring a Rust toolchain.
**Verified by:** `crates/tran-tokens-codegen/src/screens_schema.rs`, `crates/tran-tokens-codegen/tests/generated_files.rs`, `tooling/screens-check/screens-check.test.mjs`.

### REQ-SCR-013 [verified] Screen statechart export for screen states and transitions

`crates/tran-tokens-codegen` MUST emit a machine-readable statechart at
`packages/core-ts/src/generated/screens.statechart.json` conforming to W3C SCXML / XState JSON schema. The statechart
MUST model top-level screens (`splash`, `auth_welcome`, `eligibility`, `auditor`), initial states, sub-states, and
transitions triggered by user actions, system events, and errors.
**Verified by:** `crates/tran-tokens-codegen/src/screens_statechart.rs`, `crates/tran-tokens-codegen/tests/generated_files.rs`, `tooling/screens-check/screens-check.test.mjs`.
