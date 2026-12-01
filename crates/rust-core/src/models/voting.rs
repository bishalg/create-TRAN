use std::fmt;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{de, Deserialize, Deserializer, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct VoteEligibilityRequest {
    /// Whole years; preferred when birth date is unknown on the client.
    pub age: u16,
    /// Optional ISO birth date (`YYYY-MM-DD`) — server derives age when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub birthdate: Option<NaiveDate>,
}

/// The wire shape. Deserialized only from a map: serde's derive would also accept a sequence, so
/// `[20]` would be read as `{ "age": 20 }` (REQ-ROB-010, `FM-S09`).
#[derive(Deserialize)]
struct VoteEligibilityRequestWire {
    age: u16,
    #[serde(default, deserialize_with = "strict_iso_date")]
    birthdate: Option<NaiveDate>,
}

impl<'de> Deserialize<'de> for VoteEligibilityRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectOnly;

        impl<'de> de::Visitor<'de> for ObjectOnly {
            type Value = VoteEligibilityRequest;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<A: de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let wire = VoteEligibilityRequestWire::deserialize(
                    de::value::MapAccessDeserializer::new(map),
                )?;
                Ok(VoteEligibilityRequest {
                    age: wire.age,
                    birthdate: wire.birthdate,
                })
            }
        }

        deserializer.deserialize_map(ObjectOnly)
    }
}

/// `birthdate` through [`crate::voting::parse_iso_date`], so the wire accepts exactly what every
/// client sends: `YYYY-MM-DD`, nothing chrono is lenient about.
fn strict_iso_date<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<NaiveDate>, D::Error> {
    Option::<String>::deserialize(deserializer)?
        .map(|raw| {
            crate::voting::parse_iso_date(&raw)
                .ok_or_else(|| de::Error::custom("birthdate must be a YYYY-MM-DD calendar date"))
        })
        .transpose()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VoteEligibilityResponse {
    pub eligibility_id: Uuid,
    pub eligible: bool,
    pub age: u16,
    pub minimum_age: u16,
    pub country_code: String,
    pub country_source: String,
    pub client_ip: String,
    pub reason: String,
    pub evaluated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // Verifies: REQ-ROB-010 — the developer message says what shape was expected.
    #[test]
    fn a_non_object_body_is_rejected_as_not_an_object() {
        let err = serde_json::from_str::<VoteEligibilityRequest>("[20]").unwrap_err();
        assert!(err.to_string().contains("a JSON object"), "{err}");
    }

    #[test]
    fn an_invalid_field_type_in_object_is_rejected() {
        let err =
            serde_json::from_str::<VoteEligibilityRequest>(r#"{"age": "twenty"}"#).unwrap_err();
        assert!(err.to_string().contains("invalid type"), "{err}");
    }

    #[test]
    fn an_invalid_birthdate_is_rejected() {
        let err = serde_json::from_str::<VoteEligibilityRequest>(
            r#"{"age": 20, "birthdate": "not-a-date"}"#,
        )
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("birthdate must be a YYYY-MM-DD calendar date"),
            "{err}"
        );

        let err2 =
            serde_json::from_str::<VoteEligibilityRequest>(r#"{"age": 20, "birthdate": 123}"#)
                .unwrap_err();
        assert!(err2.to_string().contains("invalid type"), "{err2}");
    }

    #[test]
    fn vote_eligibility_response_round_trip() {
        let resp = VoteEligibilityResponse {
            eligibility_id: Uuid::new_v4(),
            eligible: true,
            age: 20,
            minimum_age: 18,
            country_code: "US".to_string(),
            country_source: "ip".to_string(),
            client_ip: "127.0.0.1".to_string(),
            reason: "eligible".to_string(),
            evaluated_at: Utc::now(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        let back: VoteEligibilityResponse = serde_json::from_str(&json).unwrap();
        assert_eq!(resp, back);
    }

    #[test]
    fn vote_eligibility_request_serialization() {
        let req_with = VoteEligibilityRequest {
            age: 18,
            birthdate: Some(NaiveDate::from_ymd_opt(2000, 1, 1).unwrap()),
        };
        let json_with = serde_json::to_string(&req_with).unwrap();
        assert!(json_with.contains("birthdate"));

        let req_without = VoteEligibilityRequest {
            age: 18,
            birthdate: None,
        };
        let json_without = serde_json::to_string(&req_without).unwrap();
        assert!(!json_without.contains("birthdate"));
        let back: VoteEligibilityRequest = serde_json::from_str(&json_without).unwrap();
        assert_eq!(req_without, back);
    }
}
