//! W3C SCXML / XState compatible statechart representation of screen states and transitions (REQ-SCR-013).
//! Declares how user actions, system events, and errors transition between screens and sub-states.

use serde_json::json;

pub fn render_screens_statechart() -> String {
    let statechart = json!({
        "$schema": "https://xstate.js.org/schema/v1.json",
        "id": "tran-application",
        "description": "Cross-platform screen transition statechart aligning with W3C SCXML / XState (ADR-0054, REQ-SCR-013)",
        "initial": "splash",
        "states": {
            "splash": {
                "description": "App initialization and session bootstrap",
                "on": {
                    "SESSION_RESTORED_VOTER": { "target": "eligibility", "description": "Citizen voter session restored" },
                    "SESSION_RESTORED_AUDITOR": { "target": "auditor", "description": "Election auditor session restored" },
                    "NO_SESSION": { "target": "auth_welcome", "description": "Unauthenticated first launch" }
                }
            },
            "auth_welcome": {
                "description": "Role branching and sign in entrypoint",
                "on": {
                    "CONTINUE_AS_VOTER": { "target": "eligibility", "description": "User taps voter-branch-button" },
                    "CONTINUE_AS_AUDITOR": { "target": "auditor", "description": "User taps auditor-branch-button" },
                    "SELECT_LANGUAGE": { "target": "auth_welcome", "description": "User switches language picker" }
                }
            },
            "eligibility": {
                "description": "Citizen voter eligibility dashboard",
                "initial": "idle",
                "states": {
                    "idle": {
                        "description": "Initial input state waiting for user interaction",
                        "on": {
                            "CHECK_INVALID": { "target": "validation_failed" },
                            "CHECK_VALID_ELIGIBLE": { "target": "verdict_shown" },
                            "CHECK_VALID_INELIGIBLE": { "target": "not_yet_eligible" },
                            "CHECK_API_OFFLINE": { "target": "api_unreachable" },
                            "USE_LOCATION": { "target": "location_priming" },
                            "SIGN_OUT": { "target": "sign_out_confirm" },
                            "DELETE_ACCOUNT": { "target": "delete_account_confirm" },
                            "UPGRADE_REQUIRED": { "target": "update_required" }
                        }
                    },
                    "validation_failed": {
                        "description": "Input validation error message displayed",
                        "on": {
                            "INPUT_CHANGED": { "target": "idle" }
                        }
                    },
                    "verdict_shown": {
                        "description": "Eligibility verdict and source displayed",
                        "on": {
                            "INPUT_CHANGED": { "target": "idle" },
                            "SIGN_OUT": { "target": "sign_out_confirm" },
                            "DELETE_ACCOUNT": { "target": "delete_account_confirm" }
                        }
                    },
                    "not_yet_eligible": {
                        "description": "Age below voting threshold; notification control available",
                        "on": {
                            "REQUEST_NOTIFY": { "target": "notify_priming" },
                            "INPUT_CHANGED": { "target": "idle" },
                            "SIGN_OUT": { "target": "sign_out_confirm" },
                            "DELETE_ACCOUNT": { "target": "delete_account_confirm" }
                        }
                    },
                    "api_unreachable": {
                        "description": "Network offline banner displayed",
                        "on": {
                            "RETRY_CHECK": { "target": "verdict_shown" }
                        }
                    },
                    "location_priming": {
                        "description": "Location explanation priming dialog",
                        "on": {
                            "PRIMING_CONTINUE": { "target": "idle" },
                            "PRIMING_DISMISS": { "target": "idle" },
                            "DENIED_PERMANENTLY": { "target": "location_settings_offered" }
                        }
                    },
                    "location_settings_offered": {
                        "description": "Location settings redirection notice",
                        "on": {
                            "OPEN_SETTINGS": { "target": "idle" }
                        }
                    },
                    "notify_priming": {
                        "description": "Notification explanation priming dialog",
                        "on": {
                            "PRIMING_CONTINUE": { "target": "idle" },
                            "PRIMING_DISMISS": { "target": "idle" },
                            "DENIED_PERMANENTLY": { "target": "notify_settings_offered" }
                        }
                    },
                    "notify_settings_offered": {
                        "description": "Notification settings redirection notice",
                        "on": {
                            "OPEN_SETTINGS": { "target": "idle" }
                        }
                    },
                    "sign_out_confirm": {
                        "description": "Sign out confirmation dialog",
                        "on": {
                            "CONFIRM_SIGN_OUT": { "target": "#tran-application.auth_welcome" },
                            "CANCEL_SIGN_OUT": { "target": "idle" }
                        }
                    },
                    "delete_account_confirm": {
                        "description": "Account deletion confirmation dialog",
                        "on": {
                            "CONFIRM_DELETE": { "target": "#tran-application.auth_welcome" },
                            "CANCEL_DELETE": { "target": "idle" }
                        }
                    },
                    "toast_shown": {
                        "description": "Server acknowledgement toast visible",
                        "on": {
                            "DISMISS_TOAST": { "target": "idle" }
                        }
                    },
                    "update_required": {
                        "type": "final",
                        "description": "Blocking upgrade notice (HTTP 426) requiring client update"
                    }
                }
            },
            "auditor": {
                "description": "Election auditor country rule review dashboard",
                "initial": "idle",
                "states": {
                    "idle": {
                        "description": "Auditor rule table displayed",
                        "on": {
                            "SIGN_OUT": { "target": "sign_out_confirm" },
                            "DELETE_ACCOUNT": { "target": "delete_account_confirm" }
                        }
                    },
                    "sign_out_confirm": {
                        "description": "Sign out confirmation dialog",
                        "on": {
                            "CONFIRM_SIGN_OUT": { "target": "#tran-application.auth_welcome" },
                            "CANCEL_SIGN_OUT": { "target": "idle" }
                        }
                    },
                    "delete_account_confirm": {
                        "description": "Account deletion confirmation dialog",
                        "on": {
                            "CONFIRM_DELETE": { "target": "#tran-application.auth_welcome" },
                            "CANCEL_DELETE": { "target": "idle" }
                        }
                    }
                }
            }
        }
    });

    let formatted = serde_json::to_string_pretty(&statechart).expect("statechart is plain data");
    format!("{formatted}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Verifies: REQ-SCR-013
    #[test]
    fn renders_valid_screens_statechart() {
        let sc_str = render_screens_statechart();
        let sc: serde_json::Value = serde_json::from_str(&sc_str).expect("valid json statechart");

        assert_eq!(sc["id"], "tran-application");
        assert_eq!(sc["initial"], "splash");
        assert!(sc["states"]["eligibility"]["states"]["idle"]["on"]["SIGN_OUT"].is_object());
        assert!(sc["states"]["eligibility"]["states"]["not_yet_eligible"].is_object());
        assert_eq!(
            sc["states"]["eligibility"]["states"]["sign_out_confirm"]["on"]["CONFIRM_SIGN_OUT"]
                ["target"],
            "#tran-application.auth_welcome"
        );
    }
}
