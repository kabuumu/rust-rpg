use std::collections::BTreeMap;
use std::path::PathBuf;

use rpg_core::{
    preview_character_creation, state_hash, CharacterCreationSpec, ContentRegistry, GameState,
    SkillKind, ZoneId,
};

fn load_reg() -> ContentRegistry {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let data_dir = manifest_dir.parent().unwrap().join("data");
    ContentRegistry::load_from_dir(&data_dir).expect("load data/*.toml")
}

#[test]
fn test_all_unified_presets_load_and_match_preview_1_to_1_across_all_starting_areas() {
    let reg = load_reg();
    assert!(
        reg.progression.character_presets.len() >= 6,
        "expected Traveller, Pyromancer, Fighter, Thief, Diplomat, Archmage presets"
    );

    let zones = [ZoneId::Village, ZoneId::Dungeon, ZoneId::World, ZoneId::Frontier];

    for preset in &reg.progression.character_presets {
        let spec = CharacterCreationSpec::from_preset(&preset.id, &reg)
            .unwrap_or_else(|e| panic!("preset '{}' failed: {e}", preset.id));
        let prev = preview_character_creation(&spec, &reg)
            .unwrap_or_else(|e| panic!("preview for '{}' failed: {e}", preset.id));

        assert!(!prev.is_custom, "preset '{}' should not be flagged custom", preset.id);
        assert_eq!(prev.spec.preset_id.as_deref(), Some(preset.id.as_str()));

        for &zone in &zones {
            let s1 = GameState::new_with_character(zone, 42, &spec, &reg)
                .unwrap_or_else(|e| panic!("launch '{}' into {:?} failed: {e}", preset.id, zone));
            let s2 = GameState::new_with_character(zone, 42, &spec, &reg)
                .unwrap_or_else(|e| panic!("second launch '{}' into {:?} failed: {e}", preset.id, zone));
            assert_eq!(
                state_hash(&s1),
                state_hash(&s2),
                "deterministic replay hash mismatch for '{}' in {:?}",
                preset.id,
                zone
            );

            let p = s1.player().expect("player actor present");
            assert_eq!(p.character_level, prev.level, "level parity ({}/{:?})", preset.id, zone);
            assert_eq!(
                p.skill_ups_toward_level, prev.skill_ups_toward_level,
                "skill_ups_toward_level parity ({}/{:?})",
                preset.id, zone
            );
            assert_eq!(p.max_hp, prev.max_hp, "max_hp parity ({}/{:?})", preset.id, zone);
            assert_eq!(p.hp, prev.max_hp, "turn 1 hp full ({}/{:?})", preset.id, zone);
            assert_eq!(
                p.max_stamina, prev.max_stamina,
                "max_stamina parity ({}/{:?})",
                preset.id, zone
            );
            assert_eq!(
                p.effective_speed(&reg),
                prev.effective_speed,
                "effective_speed parity ({}/{:?})",
                preset.id,
                zone
            );
            assert_eq!(
                p.move_ticks(1, 0, false, &reg),
                prev.move_ticks,
                "move_ticks parity ({}/{:?})",
                preset.id,
                zone
            );
            assert_eq!(
                p.perception_skill, prev.perception,
                "perception parity ({}/{:?})",
                preset.id, zone
            );
            assert_eq!(p.gold, prev.starting_gold, "gold parity ({}/{:?})", preset.id, zone);
            assert_eq!(
                p.known_spells, prev.known_spells,
                "known_spells parity ({}/{:?})",
                preset.id, zone
            );
            for sk in SkillKind::ALL {
                let key = format!("{sk:?}");
                assert_eq!(
                    p.base_skill_level(sk),
                    prev.skills[&key],
                    "base skill {:?} parity ({}/{:?})",
                    sk,
                    preset.id,
                    zone
                );
                assert_eq!(
                    p.skill_value(sk, &reg),
                    prev.effective_skills[&key],
                    "effective skill {:?} parity ({}/{:?})",
                    sk,
                    preset.id,
                    zone
                );
            }
        }
    }
}

#[test]
fn test_level1_traveller_vs_pyromancer_vs_archmage_progression_scaling() {
    let reg = load_reg();
    let p_cfg = &reg.progression;

    let trav_spec = CharacterCreationSpec::from_preset("traveller", &reg).unwrap();
    let trav = preview_character_creation(&trav_spec, &reg).unwrap();
    assert_eq!(trav.level, 1);
    assert_eq!(trav.max_hp, p_cfg.starting_max_hp);
    assert_eq!(trav.max_stamina, p_cfg.starting_max_stamina);
    assert!(trav.known_spells.is_empty());
    assert_eq!(trav.max_spell_reach, 0);
    assert_eq!(trav.safe_containment_tier, 0);

    let pyro_spec = CharacterCreationSpec::from_preset("arcane_pyromancer", &reg).unwrap();
    let pyro = preview_character_creation(&pyro_spec, &reg).unwrap();
    assert_eq!(pyro.level, 1);
    assert_eq!(pyro.effective_arcane_skill, 25);
    assert_eq!(pyro.effective_force_skill, 25);
    assert_eq!(pyro.max_spell_reach, 5);
    assert_eq!(pyro.safe_containment_tier, 2);
    assert!(pyro.known_spells.contains(&"fire_rift".to_string()));
    assert!(pyro.known_spells.contains(&"force_pulse".to_string()));
    assert!(pyro.arcane_interference < 0.25);

    let arch_spec = CharacterCreationSpec::from_preset("archmage", &reg).unwrap();
    let arch = preview_character_creation(&arch_spec, &reg).unwrap();
    assert_eq!(arch.level, 18);
    assert_eq!(arch.effective_arcane_skill, 90);
    assert_eq!(arch.effective_force_skill, 90);
    assert_eq!(arch.max_spell_reach, 12);
    assert_eq!(arch.safe_containment_tier, 4);
    assert!(arch.max_hp > pyro.max_hp);
    assert!(arch.max_stamina > pyro.max_stamina);
    assert_eq!(
        arch.max_hp,
        p_cfg.starting_max_hp + (arch.level as i32 - 1) * p_cfg.hp_per_level
    );
    assert!(arch.known_spells.contains(&"fire_rift".to_string()));
    assert!(arch.known_spells.contains(&"force_pulse".to_string()));
}

#[test]
fn test_custom_level_and_skill_tweaks_transition_preset_to_custom_and_stay_consistent() {
    let reg = load_reg();
    let mut spec = CharacterCreationSpec::from_preset("traveller", &reg).unwrap();
    assert_eq!(spec.preset_id.as_deref(), Some("traveller"));

    // Tweaking one skill transitions cleanly to Custom without wiping other fields
    spec.skills.insert(SkillKind::Melee, 44);
    let prev = preview_character_creation(&spec, &reg).unwrap();
    assert!(prev.is_custom);
    assert_eq!(prev.preset_name, "Custom");
    // +24 skill-ups above Lv 1 baseline (160) -> +3 levels -> Level 4
    assert_eq!(prev.level, 4);
    assert_eq!(prev.skill_ups_toward_level, 0);
    assert_eq!(prev.spec.kit_id.as_deref(), Some("traveller"));
    assert_eq!(prev.spec.starting_weapons, vec!["arming_sword".to_string()]);

    // Using set_target_level(12) adjusts skills deterministically so derived level == 12
    spec.set_target_level(12, &reg);
    let prev12 = preview_character_creation(&spec, &reg).unwrap();
    assert_eq!(prev12.level, 12);
    assert_eq!(
        prev12.max_hp,
        reg.progression.starting_max_hp + 11 * reg.progression.hp_per_level
    );

    // Custom build with Fire only + heavy plate reflects arcane_interference on containment
    let mut custom_battlemage = CharacterCreationSpec {
        preset_id: None,
        skills: BTreeMap::from([
            (SkillKind::Melee, 50),
            (SkillKind::BlockArmour, 50),
            (SkillKind::Arcane, 60),
            (SkillKind::Force, 20),
            (SkillKind::Dodge, 20),
            (SkillKind::Stealth, 20),
            (SkillKind::Ranged, 20),
            (SkillKind::Persuasion, 20),
        ]),
        kit_id: Some("heavy".to_string()),
        magic_schools: vec!["fire".to_string()],
        starting_weapons: vec!["arming_sword".to_string()],
    };
    let bm_prev = preview_character_creation(&custom_battlemage, &reg).unwrap();
    assert!(bm_prev.is_custom);
    assert_eq!(bm_prev.known_spells, vec!["fire_rift".to_string()]);
    assert!(bm_prev.arcane_interference > 0.0);
    assert!(bm_prev.effective_arcane_skill < 60);

    // 1:1 parity with Turn 1 state in Village
    let state = GameState::new_with_character(ZoneId::Village, 99, &custom_battlemage, &reg)
        .expect("custom battlemage village");
    let p = state.player().unwrap();
    assert_eq!(p.character_level, bm_prev.level);
    assert_eq!(p.max_hp, bm_prev.max_hp);
    assert_eq!(p.max_stamina, bm_prev.max_stamina);
    assert_eq!(p.effective_speed(&reg), bm_prev.effective_speed);
    assert_eq!(p.move_ticks(1, 0, false, &reg), bm_prev.move_ticks);
    assert_eq!(p.known_spells, bm_prev.known_spells);

    // Reject invalid specs cleanly
    custom_battlemage.magic_schools = vec!["void_nonexistent".to_string()];
    assert!(preview_character_creation(&custom_battlemage, &reg).is_err());
}
