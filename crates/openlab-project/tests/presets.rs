use openlab_dsp::{Insert, PRESETS};
use openlab_project::{read_preset, write_preset};
use std::fs;
#[test]
fn stock_chain_preserves_order_and_bypass_and_rejects_unknown_or_oversized_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Vocal.olpreset");
    let rack: Vec<_> = PRESETS
        .iter()
        .enumerate()
        .map(|(i, (_, settings))| Insert {
            enabled: i % 2 == 0,
            settings: *settings,
        })
        .collect();
    write_preset(&path, &rack).unwrap();
    assert!(write_preset(&path, &rack).is_err());
    assert_eq!(read_preset(&path).unwrap(), rack);
    let good: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (pointer, value) in [
        ("/schema_version", 2.into()),
        ("/nodes/0/version", 99.into()),
        ("/nodes/0/physical/hz", 0.into()),
        ("/routing", "unknown".into()),
    ] {
        let mut changed = good.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        fs::write(&path, serde_json::to_vec(&changed).unwrap()).unwrap();
        assert!(read_preset(&path).is_err());
    }
    let mut changed = good;
    changed["nodes"][0]["physical"]["external_state"] = "../state".into();
    fs::write(&path, serde_json::to_vec(&changed).unwrap()).unwrap();
    assert!(read_preset(&path).is_err());
    fs::write(&path, vec![b' '; 128 * 1024 + 1]).unwrap();
    assert!(read_preset(&path).is_err());
}

#[test]
fn vocal_chains_round_trip_their_names_and_processor_parameters() {
    let dir = tempfile::tempdir().unwrap();
    for expected_name in ["Laroi Preset", "midwxst"] {
        let (_, effects) = openlab_dsp::FACTORY_CHAINS
            .iter()
            .find(|(name, _)| *name == expected_name)
            .unwrap();
        let path = dir.path().join(format!("{expected_name}.olpreset"));
        let rack: Vec<_> = effects
            .iter()
            .copied()
            .map(|settings| Insert {
                enabled: true,
                settings,
            })
            .collect();
        write_preset(&path, &rack).unwrap();
        let (name, imported) = openlab_project::read_named_preset(&path).unwrap();
        assert_eq!(name, expected_name);
        assert_eq!(imported, rack);
        let mut doc: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for (node, legacy_keys) in [
            (0, &["makeup_db", "mix"][..]),
            (1, &["hold_ms", "range_db"]),
            (2, &["split_band", "range_db"]),
            (6, &["pre_delay_ms"]),
        ] {
            let processor = doc["nodes"][node]["physical"].as_object_mut().unwrap();
            for key in legacy_keys {
                processor.remove(*key).unwrap();
            }
        }
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        assert_eq!(read_preset(&path).unwrap(), rack);
        doc["nodes"][3]["physical"]["private_payload"] = "unexpected".into();
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        assert!(openlab_project::read_named_preset(&path).is_err());
    }
}

#[test]
fn individually_added_vocal_effects_round_trip_with_the_new_controls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Vocal settings.olpreset");
    let rack: Vec<_> = openlab_dsp::VOCAL_STOCK
        .iter()
        .map(|&settings| Insert {
            enabled: true,
            settings,
        })
        .collect();
    write_preset(&path, &rack).unwrap();
    assert_eq!(read_preset(&path).unwrap(), rack);
}
