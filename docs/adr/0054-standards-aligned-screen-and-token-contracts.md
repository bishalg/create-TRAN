# ADR-0054 Align screen contract and design tokens with W3C standards (DTCG 2025.10, WAI-ARIA, Core-AAM)

**Status:** accepted · **Date:** 2026-11-15 · **Spec:** [021](../specs/021-screen-contract.md), [013](../specs/013-codegen.md)

## Context

In ADR-0005, ADR-0018, and ADR-0038, Rust was established as the single source of truth for design tokens and screen
contracts. However, the serialized representations used internal conventions:

1. `ElementKind` used custom names (`field`, `live_region`, `banner`, `segmented`). In WAI-ARIA, `banner` is a landmark
   (page header `<header>`), whereas TRAN's offline banner is an informative status notice (`role="status"`).
2. `tokens.json` was an internal snapshot of `TokensJsonSnapshot` for `@tran/core` TypeScript codegen, rather than
   the W3C Design Tokens Community Group (DTCG) standard.
3. Conformance checks in `tooling/screens-check/` checked ad-hoc per-platform role lists rather than the W3C Core
   Accessibility API Mappings (Core-AAM 1.2).

## Decision

1. **Explicit ARIA Roles & Core-AAM:**
   - Every `Element` in `crates/rust-core/src/screens/model.rs` carries an explicit `role: AriaRole` (`textbox`,
     `button`, `link`, `status`, `alert`, `dialog`, `radiogroup`, `tablist`, `progressbar`, `generic`) and an optional
     `apg_pattern: Option<&'static str>` reference to WAI-ARIA Authoring Practices Guide patterns.
   - An in-page status notice (such as `offline-notice`) declares `AriaRole::Status`, eliminating ambiguity with the
     landmark `banner` role.
   - `tooling/screens-check/screens-check.mjs` derives valid platform roles (Web AX, iOS `XCUIElement.ElementType`,
     Android Compose `Role`) directly from W3C Core-AAM 1.2 mappings.

2. **DTCG 2025.10 & Resolver Module Export:**
   - `crates/tran-tokens-codegen` renders `packages/core-ts/src/generated/tokens.dtcg.json` adhering to the stable
     W3C DTCG 2025.10 specification (`$value`, `$type`, `$description`).
   - A companion DTCG Resolver Module document (`tokens.resolver.json`) is emitted mapping contextual theme modes
     (`light`, `dark`, `black`, `sepia`).
   - `tokens.json` and `tokens.ts` are preserved for backward compatibility.

3. **Normative WCAG 2.2 Citations:**
   - `TouchClass::Control` (44 pt iOS, 48 dp Android, 24 CSS px Web) cites WCAG 2.2 SC 2.5.8 (Target Size Minimum).
   - `TouchClass::Primary` (44 CSS px Web, 44 pt iOS, 48 dp Android) cites WCAG 2.2 SC 2.5.5 (Target Size Enhanced),
     Apple HIG, and Google Material Design 3.

4. **JSON Schema for Machine Validation:**
   - `crates/tran-tokens-codegen` emits `packages/core-ts/src/generated/screens.schema.json` (JSON Schema Draft 2020-12),
     enabling editors, external validators, and AI agents to validate `screens.json` offline without Rust toolchain setup.

5. **Machine-Readable Statechart (SCXML / XState):**
   - `crates/tran-tokens-codegen` emits `packages/core-ts/src/generated/screens.statechart.json`, formally defining screen
     destinations, sub-states (`idle`, `validation_failed`, `verdict_shown`, `not_yet_eligible`, `api_unreachable`), and
     event transitions.

## Alternatives considered

- **Rename `ElementKind` entirely to ARIA roles:** Rejected: preserving `kind` keeps backward compatibility with
  existing platform manifests, while `role` provides the standardized semantic ARIA role.
- **Replace `tokens.json` with DTCG format directly:** Rejected: breaking `tokens.json` would disrupt existing
  TypeScript imports and tooling; emitting `tokens.dtcg.json` alongside `tokens.json` provides open interoperability
  without breaking existing builds.

## Consequences

- External tooling (Figma Tokens Studio, Style Dictionary, AI agents) can consume DTCG-compliant design tokens.
- Conformance testing is grounded in official W3C accessibility mappings rather than hand-tuned heuristics.
- All platforms continue to be generated from Rust as the single source of truth.
