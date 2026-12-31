use std::collections::BTreeMap;

use crate::actor::{Actor, CharacterCreationSpec};
use crate::dungeon::{apply_starting_weapons, GeneratedSlice};
use crate::grid::{Footprint, TileGrid, TileKind, TileSurface, ZoneId, ZonePortal};
use crate::items::{ContentRegistry, ShrineConfig};
use crate::model_schema::DungeonPropPlacement;
use crate::world::SubRegionBox;

pub struct GeneratedShrine {
    pub slice: GeneratedSlice,
    pub portals: Vec<ZonePortal>,
    pub sub_regions: Vec<SubRegionBox>,
    pub player_spawn: (i32, i32),
    pub archetype_id: String,
    pub character_spec: Option<CharacterCreationSpec>,
    pub starting_weapons: Vec<String>,
}

fn spawn_player_for_shrine(
    reg: &ContentRegistry,
    character_spec: Option<&CharacterCreationSpec>,
    spawn: (i32, i32),
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<(Actor, String, Option<CharacterCreationSpec>, Vec<String>), String> {
    let base_role = reg.progression.base_creature_role.as_str();
    let base_def = reg
        .first_creature_by_role(base_role)
        .or_else(|| reg.first_creature_by_role("player"))
        .ok_or_else(|| {
            format!(
                "No playable creature with role '{base_role}' or 'player' in creatures.toml"
            )
        })?;
    let mut player = Actor::from_creature_def(
        *next_actor_id,
        base_def,
        spawn.0,
        spawn.1,
        next_item_id,
        reg,
    )?;
    *next_actor_id += 1;
    player.facing = (0, -1);

    let spec = match character_spec {
        Some(s) => s.clone(),
        None => CharacterCreationSpec::level1_default(reg),
    };
    let norm = player.apply_character_creation_spec(&spec, next_item_id, reg)?;
    let weapons = norm.starting_weapons.clone();
    apply_starting_weapons(&mut player, &weapons, next_item_id, reg)?;
    let archetype_id = norm.label_id();
    Ok((player, archetype_id, Some(norm), weapons))
}

pub fn generate_shrine_from_config(
    reg: &ContentRegistry,
    character_spec: Option<&CharacterCreationSpec>,
    next_actor_id: &mut u64,
    next_item_id: &mut u64,
) -> Result<GeneratedShrine, String> {
    let cfg: &ShrineConfig = &reg.shrine;
    let w = cfg.width;
    let h = cfg.height;
    let mut grid = TileGrid::new(w, h, TileKind::Floor);

    // Base outdoor clearing: lush grass with dirt approach footpath leading south to exit
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            grid.set_surface(x, y, TileSurface::Grass);
        }
    }

    // Perimeter boundary trees/hedgerow (1-tile border of solid perimeter walls except south exit)
    for x in 0..w as i32 {
        grid.set(x, 0, TileKind::PropSolid);
        if x < cfg.exit_portal.x || x >= cfg.exit_portal.x + cfg.exit_portal.w as i32 {
            grid.set(x, h as i32 - 1, TileKind::PropSolid);
        }
    }
    for y in 0..h as i32 {
        grid.set(0, y, TileKind::PropSolid);
        grid.set(w as i32 - 1, y, TileKind::PropSolid);
    }

    // Worn dirt footpath from south exit north to the sanctuary steps
    let path_x0 = cfg.exit_portal.x;
    let path_x1 = cfg.exit_portal.x + cfg.exit_portal.w as i32;
    let sanct_bottom = cfg.sanctuary_rect.y + cfg.sanctuary_rect.h as i32;
    for y in (sanct_bottom - 1)..(h as i32) {
        for x in path_x0..path_x1 {
            grid.set_surface(x, y, TileSurface::Dirt);
        }
    }

    // Flagstone sanctuary courtyard
    let sx0 = cfg.sanctuary_rect.x;
    let sy0 = cfg.sanctuary_rect.y;
    let sx1 = sx0 + cfg.sanctuary_rect.w as i32;
    let sy1 = sy0 + cfg.sanctuary_rect.h as i32;
    for y in sy0..sy1 {
        for x in sx0..sx1 {
            // Chamfer corners slightly for an ancient circular/octagonal shrine feel
            let dx_edge = (x - sx0).min(sx1 - 1 - x);
            let dy_edge = (y - sy0).min(sy1 - 1 - y);
            if dx_edge == 0 && dy_edge == 0 {
                continue;
            }
            let surf = if dx_edge == 0 || dy_edge == 0 {
                TileSurface::Cobble
            } else {
                TileSurface::KeepStone
            };
            grid.set_surface(x, y, surf);
        }
    }

    // Weathered sanctuary pillars
    for p in &cfg.pillars {
        grid.set(p.x, p.y, TileKind::Pillar);
    }

    // Overgrown mossy rubble
    for r in &cfg.rubble {
        grid.set(r.x, r.y, TileKind::Rubble);
    }

    let mut props: Vec<DungeonPropPlacement> = Vec::new();
    let mut next_prop_id: u32 = 1;

    // Central Sacred Sun-Oath Altar (interactive dialogue prop)
    grid.set(cfg.altar.x, cfg.altar.y, TileKind::PropSolid);
    props.push(DungeonPropPlacement {
        id: next_prop_id,
        x: cfg.altar.x,
        y: cfg.altar.y,
        tile_model_id: cfg.altar.tile_model_id.clone(),
        yaw_deg: 0.0,
        palette_overrides: BTreeMap::new(),
        building_id: None,
        cutaway_role: None,
        light_radius: cfg.altar.light_radius,
        distractible: false,
        distraction_noise_radius: 0,
        distraction_volume: 0,
        distraction_label: None,
        extinguishable: false,
        extinguished: false,
        hit_count: 0,
        dialogue_id: Some(cfg.altar.dialogue_id.clone()),
        interact_label: Some(cfg.altar.interact_label.clone()),
        cursed_light_radius: if cfg.altar.cursed_light_radius > 0.0 {
            Some(cfg.altar.cursed_light_radius)
        } else {
            None
        },
    });
    next_prop_id += 1;

    // Flanking braziers & sanctuary lanterns
    for pr in &cfg.props {
        grid.set(pr.x, pr.y, TileKind::PropSolid);
        props.push(DungeonPropPlacement {
            id: next_prop_id,
            x: pr.x,
            y: pr.y,
            tile_model_id: pr.tile_model_id.clone(),
            yaw_deg: 0.0,
            palette_overrides: BTreeMap::new(),
            building_id: None,
            cutaway_role: None,
            light_radius: pr.light_radius,
            distractible: false,
            distraction_noise_radius: 0,
            distraction_volume: 0,
            distraction_label: None,
            extinguishable: false,
            extinguished: false,
            hit_count: 0,
            dialogue_id: None,
            interact_label: None,
            cursed_light_radius: None,
        });
        next_prop_id += 1;
    }

    // Woodland trees framing the clearing
    for t in &cfg.trees {
        grid.set(t.x, t.y, TileKind::PropSolid);
        props.push(DungeonPropPlacement {
            id: next_prop_id,
            x: t.x,
            y: t.y,
            tile_model_id: t.tile_model_id.clone(),
            yaw_deg: ((t.x * 37 + t.y * 53) % 360) as f32,
            palette_overrides: BTreeMap::new(),
            building_id: None,
            cutaway_role: None,
            light_radius: 0.0,
            distractible: false,
            distraction_noise_radius: 0,
            distraction_volume: 0,
            distraction_label: None,
            extinguishable: false,
            extinguished: false,
            hit_count: 0,
            dialogue_id: None,
            interact_label: None,
            cursed_light_radius: None,
        });
        next_prop_id += 1;
    }

    let player_spawn = (cfg.player_spawn[0], cfg.player_spawn[1]);
    let p_fp = Footprint::new(player_spawn.0, player_spawn.1, 2, 2);
    if !grid.can_place_footprint(p_fp) {
        return Err(format!(
            "shrine.toml: player_spawn {:?} is blocked for 2x2 player footprint",
            player_spawn
        ));
    }

    let (player, archetype_id, norm_spec, starting_weapons) =
        spawn_player_for_shrine(reg, character_spec, player_spawn, next_actor_id, next_item_id)?;

    let portals = vec![ZonePortal {
        x: cfg.exit_portal.x,
        y: cfg.exit_portal.y,
        w: cfg.exit_portal.w,
        h: cfg.exit_portal.h,
        target_zone: ZoneId::Village,
        target_spawn: (0, 0),
        target_macro: None,
        opens_overworld: true,
        label: cfg.return_portal_label.clone(),
    }];

    let sub_regions = vec![
        SubRegionBox {
            x: sx0,
            y: sy0,
            w: cfg.sanctuary_rect.w,
            h: cfg.sanctuary_rect.h,
            name: "Sun-Oath Sanctuary".to_string(),
            building_id: None,
        },
        SubRegionBox {
            x: 1,
            y: 1,
            w: w.saturating_sub(2),
            h: h.saturating_sub(2),
            name: "Overgrown Clearing".to_string(),
            building_id: None,
        },
    ];

    Ok(GeneratedShrine {
        slice: GeneratedSlice {
            grid,
            actors: vec![player],
            ground_items: Vec::new(),
            props,
        },
        portals,
        sub_regions,
        player_spawn,
        archetype_id,
        character_spec: norm_spec,
        starting_weapons,
    })
}
