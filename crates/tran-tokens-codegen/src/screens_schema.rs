//! JSON Schema for `screens.json` (REQ-SCR-012).
//! Allows IDEs, agents, and CI to validate the screen contract without a Rust toolchain.

use serde_json::Value;

const SCHEMA_TEMPLATE: &str = r##"{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://create-tran.dev/schemas/screens.schema.json",
  "title": "TRAN Screen Contract Schema",
  "description": "Normative JSON Schema for screens.json native UI test catalogue and conformance oracle (ADR-0038, ADR-0054, REQ-SCR-012)",
  "type": "object",
  "required": ["scenario_bound_ms", "platform_minimums", "screens", "unreached_states"],
  "additionalProperties": false,
  "properties": {
    "scenario_bound_ms": {
      "type": "integer",
      "minimum": 0,
      "description": "Upper bound in milliseconds for a scenario step before timeout"
    },
    "platform_minimums": {
      "type": "array",
      "description": "Platform touch target and accessibility minimums citing WCAG 2.2 SC 2.5.8/2.5.5, Apple HIG, Material 3",
      "items": {
        "type": "object",
        "required": ["platform", "unit", "control", "primary_action", "largest_text_scale"],
        "additionalProperties": false,
        "properties": {
          "platform": { "type": "string", "enum": ["web", "ios", "android"] },
          "unit": { "type": "string" },
          "control": { "type": "integer", "minimum": 0 },
          "primary_action": { "type": "integer", "minimum": 0 },
          "largest_text_scale": { "type": "object" }
        }
      }
    },
    "screens": {
      "type": "array",
      "description": "The declared application screens",
      "items": {
        "type": "object",
        "required": ["id", "destination", "intent", "elements", "scenarios"],
        "additionalProperties": false,
        "properties": {
          "id": { "type": "string", "description": "Screen identifier" },
          "destination": { "type": "string", "description": "Navigation destination" },
          "intent": { "type": "string", "description": "Localization key describing the screen's user intent" },
          "elements": {
            "type": "array",
            "items": {
              "type": "object",
              "required": ["id", "kind", "role", "label", "touch", "presence", "platforms"],
              "additionalProperties": false,
              "properties": {
                "id": { "type": "string", "description": "Unique test/accessibility identifier" },
                "kind": {
                  "type": "string",
                  "enum": ["field", "button", "text", "live_region", "banner", "toast", "dialog", "segmented", "progress"]
                },
                "role": {
                  "type": "string",
                  "enum": [
                    "textbox",
                    "button",
                    "link",
                    "status",
                    "alert",
                    "dialog",
                    "radiogroup",
                    "tablist",
                    "progressbar",
                    "generic"
                  ],
                  "description": "WAI-ARIA role mapping to native accessibility APIs via Core-AAM 1.2 (REQ-SCR-010)"
                },
                "apg_pattern": {
                  "type": "string",
                  "description": "Optional WAI-ARIA Authoring Practices Guide pattern name"
                },
                "label": { "type": "string", "description": "Localization key for accessible name" },
                "touch": { "type": "string", "enum": ["control", "primary", "none"] },
                "presence": { "type": "string", "enum": ["always", "when"] },
                "state": { "type": "string", "description": "Conditional state name when presence is 'when'" },
                "platforms": {
                  "type": "array",
                  "items": { "type": "string", "enum": ["web", "ios", "android"] }
                }
              }
            }
          },
          "scenarios": {
            "type": "array",
            "items": {
              "type": "object",
              "required": ["name", "verifies", "within_ms", "platforms", "given", "when", "then"],
              "additionalProperties": false,
              "properties": {
                "name": { "type": "string" },
                "verifies": {
                  "type": "array",
                  "items": { "type": "string" }
                },
                "within_ms": { "type": "integer", "minimum": 0 },
                "platforms": {
                  "type": "array",
                  "items": { "type": "string", "enum": ["web", "ios", "android"] }
                },
                "given": { "type": "array", "items": { "$ref": "#/$defs/step" } },
                "when": { "type": "array", "items": { "$ref": "#/$defs/step" } },
                "then": { "type": "array", "items": { "$ref": "#/$defs/step" } }
              }
            }
          }
        }
      }
    },
    "unreached_states": {
      "type": "array",
      "description": "Conditional states not yet exercised by automated scenarios",
      "items": {
        "type": "object",
        "required": ["state", "reason"],
        "additionalProperties": false,
        "properties": {
          "state": { "type": "string" },
          "reason": { "type": "string" }
        }
      }
    }
  },
  "$defs": {
    "step": {
      "type": "object",
      "required": ["verb"],
      "additionalProperties": false,
      "properties": {
        "verb": { "type": "string" },
        "id": { "type": "string" },
        "value": { "type": "string" },
        "permission": { "type": "string" },
        "flag": { "type": "string" },
        "text": { "type": "string" },
        "option": { "type": "string" },
        "key": { "type": "string" },
        "args": {
          "type": "array",
          "items": {
            "type": "object",
            "required": ["name", "value"],
            "additionalProperties": false,
            "properties": {
              "name": { "type": "string" },
              "value": { "type": "string" }
            }
          }
        },
        "n": { "type": "integer", "minimum": 0 }
      }
    }
  }
}"##;

pub fn render_screens_schema() -> String {
    let schema: Value =
        serde_json::from_str(SCHEMA_TEMPLATE).expect("schema template is valid json");
    let formatted = serde_json::to_string_pretty(&schema).expect("schema is plain data");
    format!("{formatted}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Verifies: REQ-SCR-012
    #[test]
    fn renders_valid_json_schema_for_screens() {
        let schema_str = render_screens_schema();
        let schema: Value = serde_json::from_str(&schema_str).expect("valid json schema");

        assert_eq!(
            schema["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
        assert_eq!(
            schema["$id"],
            "https://create-tran.dev/schemas/screens.schema.json"
        );
        let roles = schema["properties"]["screens"]["items"]["properties"]["elements"]["items"]
            ["properties"]["role"]["enum"]
            .as_array()
            .expect("role enum");
        assert_eq!(roles.len(), 10);
        assert!(roles.iter().any(|r| r == "textbox"));
        assert!(roles.iter().any(|r| r == "alert"));
        assert!(roles.iter().any(|r| r == "status"));
    }
}
