use super::*;
use crate::protocol::{self, Decoded, ErrorCode, Response, ResponseLine};
use serde_json::{json, Value};

fn sample() -> Value {
    json!({"type":"front_quality","revision":"0a1b2c3d4e5f","job":"done","path":"direct","done":2,"planned":2,
        "direct":{"tier":"good","age":"fresh","rounds":2},
        "fronts":[{"id":"0a1b2c3d4e5f-0","tier":"failed","rank":1,"age":"fresh","rounds":1,"why":"timeout"},
                  {"id":"0a1b2c3d4e5f-1","tier":"unmeasured"}]})
}

#[test]
fn stale_rows_round_trip_with_previous_tier_and_stale_age() {
    let mut value = sample();
    value["direct"] = json!({"tier":"stale","previous_tier":"good","age":"stale","rounds":3});
    value["fronts"] = json!([{"id":"0a1b2c3d4e5f-0","tier":"stale","previous_tier":"failed","age":"stale","rounds":2}]);
    let response: QualityResponse = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(&response).unwrap(), value);
    let QualityResponse::FrontQuality { direct, fronts, .. } = response else {
        panic!("quality response")
    };
    assert_eq!(direct.previous_tier(), Some(QualityTier::Good));
    assert_eq!(
        fronts.entries()[0].previous_tier(),
        Some(QualityTier::Failed)
    );
    for target in ["direct", "front"] {
        let mut invalid = value.clone();
        let row = if target == "direct" {
            &mut invalid["direct"]
        } else {
            &mut invalid["fronts"][0]
        };
        row["previous_tier"] = json!("unknown");
        assert!(serde_json::from_value::<QualityResponse>(invalid).is_err());
    }
}

#[test]
fn stale_previous_tier_must_be_a_measured_classification() {
    for previous in [
        QualityTier::Good,
        QualityTier::Fair,
        QualityTier::Poor,
        QualityTier::Failed,
        QualityTier::Stale,
        QualityTier::Unmeasured,
    ] {
        let valid = !matches!(previous, QualityTier::Stale | QualityTier::Unmeasured);
        let row = json!({"tier":"stale","previous_tier":previous,"age":"stale"});
        assert_eq!(
            serde_json::from_value::<DirectQuality>(row.clone()).is_ok(),
            valid
        );
        let mut front = row;
        front["id"] = json!("0a1b2c3d4e5f-0");
        assert_eq!(serde_json::from_value::<FrontQuality>(front).is_ok(), valid);
        assert_eq!(
            DirectQuality::new(
                QualityTier::Stale,
                Some(previous),
                Some(QualityAge::Stale),
                None
            )
            .is_ok(),
            valid
        );
        assert_eq!(
            FrontQuality::new(
                QualityFrontRef::try_from("0a1b2c3d4e5f-0".to_owned()).unwrap(),
                QualityTier::Stale,
                Some(previous),
                None,
                Some(QualityAge::Stale),
                None,
                None
            )
            .is_ok(),
            valid
        );
    }
}

#[test]
fn previous_tier_is_required_exactly_for_stale_on_decode_and_construction() {
    for tier in [
        QualityTier::Good,
        QualityTier::Fair,
        QualityTier::Poor,
        QualityTier::Failed,
        QualityTier::Unmeasured,
        QualityTier::Stale,
    ] {
        for previous in [None, Some(QualityTier::Good)] {
            let valid = (tier == QualityTier::Stale) == previous.is_some();
            let mut row = json!({"tier":tier});
            if let Some(prior) = previous {
                row["previous_tier"] = json!(prior);
            }
            assert_eq!(
                serde_json::from_value::<DirectQuality>(row.clone()).is_ok(),
                valid
            );
            row["id"] = json!("0a1b2c3d4e5f-0");
            assert_eq!(serde_json::from_value::<FrontQuality>(row).is_ok(), valid);
            assert_eq!(
                DirectQuality::new(tier, previous, None, None).is_ok(),
                valid
            );
            assert_eq!(
                FrontQuality::new(
                    QualityFrontRef::try_from("0a1b2c3d4e5f-0".to_owned()).unwrap(),
                    tier,
                    previous,
                    None,
                    None,
                    None,
                    None
                )
                .is_ok(),
                valid
            );
        }
    }
    for mut row in [json!({"tier":"stale"}), json!({"tier":"good"})] {
        row["previous_tier"] = Value::Null;
        assert_eq!(
            serde_json::from_value::<DirectQuality>(row.clone()).is_ok(),
            row["tier"] == "good"
        );
    }
}

#[test]
fn requests_round_trip_but_active_v2_still_rejects_them() {
    for name in ["measure_fronts", "front_quality"] {
        let value = json!({"type":name});
        let request: QualityRequest = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(request).unwrap(), value);
        assert!(
            serde_json::from_value::<QualityRequest>(json!({"type":name,"url":"private"})).is_err()
        );
        let wire = serde_json::to_vec(&json!({"v":2,"id":7,"request":value})).unwrap();
        assert!(
            matches!(protocol::decode_request(&wire), Decoded::Reject { error, .. } if error.code == ErrorCode::BadRequest)
        );
    }
}

#[test]
fn replies_round_trip_without_private_fields_or_active_routing() {
    for value in [
        sample(),
        json!({"type":"measure_started","revision":"0a1b2c3d4e5f","planned":2}),
    ] {
        let response: QualityResponse = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(response).unwrap(), value);
        let wire = serde_json::to_vec(&json!({"v":2,"id":7,"result":value})).unwrap();
        assert!(protocol::decode_response(&wire).is_err());
    }
    let text = serde_json::to_string(&serde_json::from_value::<QualityResponse>(sample()).unwrap())
        .unwrap();
    for forbidden in [
        "server", "host", "port", "url", "raw_ms", "samples", "message", "null",
    ] {
        assert!(!text.contains(forbidden));
    }
    assert!(text.len() < protocol::MAX_LINE_BYTES);
}

#[test]
fn all_nested_shapes_deny_unknown_fields() {
    for key in [
        "server", "host", "port", "url", "raw_ms", "samples", "message",
    ] {
        for target in 0..3 {
            let mut value = sample();
            let object = match target {
                0 => &mut value,
                1 => &mut value["direct"],
                _ => &mut value["fronts"][0],
            };
            object
                .as_object_mut()
                .unwrap()
                .insert(key.into(), json!("private"));
            assert!(serde_json::from_value::<QualityResponse>(value).is_err());
        }
    }
    let mut value = sample();
    value["path"] = json!("unknown");
    assert!(serde_json::from_value::<QualityResponse>(value).is_err());
}

#[test]
fn bounded_opaque_references_and_optional_fields() {
    for bad in ["ABCDEF012345", "0a1b2c3d4e5", "private-host"] {
        assert!(QualityRevision::try_from(bad.to_owned()).is_err());
    }
    for bad in ["0a1b2c3d4e5f-150", "0a1b2c3d4e5f-01", "host-0"] {
        assert!(QualityFrontRef::try_from(bad.to_owned()).is_err());
    }
    assert!(QualityRounds::try_from(4).is_err());
    for field in ["rank", "rounds", "why"] {
        let mut value = json!({"id":"0a1b2c3d4e5f-0","tier":"good"});
        value[field] = match field {
            "rank" => json!(0),
            "rounds" => json!(4),
            _ => json!("timeout"),
        };
        assert!(serde_json::from_value::<FrontQuality>(value).is_err());
    }
    let entries: Vec<_> = (0..150)
        .map(|i| {
            serde_json::from_value::<FrontQuality>(
                json!({"id":format!("0a1b2c3d4e5f-{i}"),"tier":"unmeasured"}),
            )
            .unwrap()
        })
        .collect();
    assert_eq!(
        QualityFronts::try_from(entries.clone())
            .unwrap()
            .entries()
            .len(),
        150
    );
    let mut duplicate = entries;
    duplicate.push(duplicate[0].clone());
    assert!(QualityFronts::try_from(duplicate.clone()).is_err());
    assert!(QualityFronts::try_from(vec![duplicate[0].clone(), duplicate[0].clone()]).is_err());
}

#[test]
fn enum_tokens_and_existing_fronts_contract_are_stable() {
    for token in ["good", "fair", "poor", "failed", "unmeasured", "stale"] {
        assert_eq!(
            serde_json::to_value(serde_json::from_value::<QualityTier>(json!(token)).unwrap())
                .unwrap(),
            json!(token)
        );
    }
    for token in [
        "blocked_no_session",
        "measure_busy",
        "no_check_url",
        "failed",
    ] {
        assert_eq!(
            serde_json::to_value(serde_json::from_value::<QualityErrorCode>(json!(token)).unwrap())
                .unwrap(),
            json!(token)
        );
    }
    let line = protocol::encode_response(&ResponseLine::ok(
        5,
        Response::Fronts {
            fronts: vec![],
            skipped: 0,
            unlisted: 0,
        },
    ));
    assert_eq!(
        serde_json::from_str::<Value>(&line).unwrap(),
        json!({"v":2,"id":5,"result":{"type":"fronts","fronts":[],"skipped":0}})
    );
    assert!(protocol::decode_response(line.as_bytes()).is_ok());
    assert!(matches!(
        protocol::decode_request(br#"{"v":2,"id":5,"request":{"type":"list_fronts"}}"#),
        Decoded::Request(_)
    ));
}

#[test]
fn s35_cross_field_inconsistencies_are_rejected() {
    // Row level: stale age/tier mismatch, unmeasured with rounds,
    // measured with zero rounds.
    for row in [
        json!({"tier":"good","age":"stale","rounds":1}),
        json!({"tier":"stale","previous_tier":"good","age":"fresh","rounds":1}),
        json!({"tier":"unmeasured","rounds":1}),
        json!({"tier":"unmeasured","age":"fresh"}),
        json!({"tier":"good","age":"fresh","rounds":0}),
    ] {
        assert!(
            serde_json::from_value::<DirectQuality>(row).is_err(),
            "row must reject"
        );
    }
    // Response level: done > planned, done job incomplete, idle with
    // progress, front from another revision, duplicate rank.
    for mutate in [
        |v: &mut Value| v["done"] = json!(3),
        |v: &mut Value| v["done"] = json!(1),
        |v: &mut Value| v["job"] = json!("idle"),
        |v: &mut Value| v["fronts"][0]["id"] = json!("ffffffffffff-0"),
        |v: &mut Value| {
            v["fronts"][1] =
                json!({"id":"0a1b2c3d4e5f-1","tier":"poor","rank":1,"age":"fresh","rounds":1})
        },
        |v: &mut Value| {
            v["fronts"][1] =
                json!({"id":"0a1b2c3d4e5f-1","tier":"poor","rank":3,"age":"fresh","rounds":1})
        },
    ] {
        let mut value = sample();
        mutate(&mut value);
        assert!(
            serde_json::from_value::<QualityResponse>(value).is_err(),
            "response must reject"
        );
    }
    assert!(serde_json::from_value::<QualityResponse>(
        json!({"type":"measure_started","revision":"0a1b2c3d4e5f","planned":0})
    )
    .is_err());
    // The valid sample still round-trips.
    assert!(serde_json::from_value::<QualityResponse>(sample()).is_ok());
}
