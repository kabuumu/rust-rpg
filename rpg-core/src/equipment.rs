use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::items::{
    AccessoryKind, AccessoryTotals, ArmourClass, ContentRegistry, EquipSocket, HandSlot, HitZone,
    ItemInstance, ItemKind,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EquipLoadTier {
    Light,
    Medium,
    Heavy,
}

impl EquipLoadTier {
    pub fn label(self) -> &'static str {
        match self {
            EquipLoadTier::Light => "Light",
            EquipLoadTier::Medium => "Medium",
            EquipLoadTier::Heavy => "Heavy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AccessorySlot {
    Cloak,
    Neck,
    Belt,
    RingLeft,
    RingRight,
    Focus,
}

impl AccessorySlot {
    pub fn socket(self) -> EquipSocket {
        match self {
            AccessorySlot::Cloak => EquipSocket::Cloak,
            AccessorySlot::Neck => EquipSocket::Neck,
            AccessorySlot::Belt => EquipSocket::Belt,
            AccessorySlot::RingLeft => EquipSocket::RingLeft,
            AccessorySlot::RingRight => EquipSocket::RingRight,
            AccessorySlot::Focus => EquipSocket::Focus,
        }
    }

    /// Whether an accessory of `kind` may occupy this slot (rings fit either ring slot).
    pub fn accepts(self, kind: AccessoryKind) -> bool {
        matches!(
            (kind, self),
            (AccessoryKind::Cloak, AccessorySlot::Cloak)
                | (AccessoryKind::Neck, AccessorySlot::Neck)
                | (AccessoryKind::Belt, AccessorySlot::Belt)
                | (AccessoryKind::Focus, AccessorySlot::Focus)
                | (
                    AccessoryKind::Ring,
                    AccessorySlot::RingLeft | AccessorySlot::RingRight
                )
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EquipSlot {
    MainHand,
    OffHand,
    TwoHand,
    Armour,
    Accessory(AccessorySlot),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum PaperdollSlot {
    MainHand,
    OffHand,
    Armour { zone: HitZone },
    Accessory { slot: AccessorySlot },
}

impl PaperdollSlot {
    pub fn to_equip_slot(self) -> EquipSlot {
        match self {
            PaperdollSlot::MainHand => EquipSlot::MainHand,
            PaperdollSlot::OffHand => EquipSlot::OffHand,
            PaperdollSlot::Armour { .. } => EquipSlot::Armour,
            PaperdollSlot::Accessory { slot } => EquipSlot::Accessory(slot),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridItemPlacement {
    pub item: ItemInstance,
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InventoryGrid {
    pub width: u8,
    pub height: u8,
    pub placements: Vec<GridItemPlacement>,
}

impl Default for InventoryGrid {
    fn default() -> Self {
        Self::new(10, 7)
    }
}

impl InventoryGrid {
    pub fn new(width: u8, height: u8) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            placements: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.placements.len()
    }

    pub fn iter_items(&self) -> impl Iterator<Item = &ItemInstance> {
        self.placements.iter().map(|p| &p.item)
    }

    pub fn get_item(&self, item_id: u64) -> Option<&GridItemPlacement> {
        self.placements
            .iter()
            .find(|p| p.item.instance_id == item_id)
    }

    pub fn find_overlapping_items(
        &self,
        x: u8,
        y: u8,
        w: u8,
        h: u8,
        ignore_item_id: Option<u64>,
    ) -> Vec<u64> {
        let mut out = Vec::new();
        let x2 = x as u16 + w as u16;
        let y2 = y as u16 + h as u16;
        for p in &self.placements {
            if Some(p.item.instance_id) == ignore_item_id {
                continue;
            }
            let px2 = p.x as u16 + p.w as u16;
            let py2 = p.y as u16 + p.h as u16;
            let overlaps =
                (x as u16) < px2 && x2 > (p.x as u16) && (y as u16) < py2 && y2 > (p.y as u16);
            if overlaps {
                out.push(p.item.instance_id);
            }
        }
        out
    }

    pub fn can_place(&self, x: u8, y: u8, w: u8, h: u8, ignore_item_id: Option<u64>) -> bool {
        if w == 0 || h == 0 {
            return false;
        }
        if (x as u16 + w as u16) > self.width as u16 || (y as u16 + h as u16) > self.height as u16 {
            return false;
        }
        self.find_overlapping_items(x, y, w, h, ignore_item_id)
            .is_empty()
    }

    pub fn find_first_fit(&self, w: u8, h: u8) -> Option<(u8, u8)> {
        if w == 0 || h == 0 || w > self.width || h > self.height {
            return None;
        }
        for y in 0..=self.height - h {
            for x in 0..=self.width - w {
                if self.can_place(x, y, w, h, None) {
                    return Some((x, y));
                }
            }
        }
        None
    }

    pub fn place_item(
        &mut self,
        item: ItemInstance,
        x: u8,
        y: u8,
        reg: &ContentRegistry,
    ) -> Result<(), String> {
        let (w, h) = item.grid_size(reg);
        if !self.can_place(x, y, w, h, None) {
            return Err("Backpack grid space is occupied or out of bounds.".into());
        }
        self.placements.push(GridItemPlacement { item, x, y, w, h });
        Ok(())
    }

    pub fn auto_place_item(
        &mut self,
        item: ItemInstance,
        reg: &ContentRegistry,
    ) -> Result<(u8, u8), String> {
        let (w, h) = item.grid_size(reg);
        let Some((x, y)) = self.find_first_fit(w, h) else {
            return Err("Backpack grid has no space for this item.".into());
        };
        self.placements.push(GridItemPlacement { item, x, y, w, h });
        Ok((x, y))
    }

    /// Atomically merges stackable ammo into existing matching stacks up to `max_stack`,
    /// placing any remainder via `auto_place_item`. Never partially mutates existing stacks on `Err`.
    pub fn auto_place_or_stack_item(
        &mut self,
        mut item: ItemInstance,
        reg: &ContentRegistry,
    ) -> Result<(u8, u8), String> {
        if let ItemKind::Ammo(ref ammo_id) = item.kind {
            if let Some(def) = reg.ammo.get(ammo_id) {
                let matching_space: u32 = self
                    .placements
                    .iter()
                    .filter(|p| {
                        p.item.def_id() == ammo_id.as_str()
                            && p.item.material_id == item.material_id
                            && p.item.custom_name == item.custom_name
                            && p.item.quest_tag == item.quest_tag
                            && p.item.quantity < def.max_stack
                    })
                    .map(|p| def.max_stack - p.item.quantity)
                    .sum();
                let remainder = item.quantity.saturating_sub(matching_space);
                if remainder > 0 {
                    let (w, h) = item.grid_size(reg);
                    if self.find_first_fit(w, h).is_none() {
                        return Err("Backpack grid has no space for this item.".into());
                    }
                }
                let mut last_pos = None;
                for p in &mut self.placements {
                    if p.item.def_id() == ammo_id.as_str()
                        && p.item.material_id == item.material_id
                        && p.item.custom_name == item.custom_name
                        && p.item.quest_tag == item.quest_tag
                        && p.item.quantity < def.max_stack
                    {
                        let space = def.max_stack - p.item.quantity;
                        let transfer = space.min(item.quantity);
                        p.item.quantity += transfer;
                        item.quantity -= transfer;
                        last_pos = Some((p.x, p.y));
                        if item.quantity == 0 {
                            return Ok((p.x, p.y));
                        }
                    }
                }
                if item.quantity == 0 {
                    if let Some(pos) = last_pos {
                        return Ok(pos);
                    }
                }
            }
        }
        self.auto_place_item(item, reg)
    }

    /// Places all `items` into the grid atomically: sorts largest-first, attempts direct placement
    /// first, and falls back to defragmenting existing placements so packed swaps (e.g. 2H <-> 1H+Shield)
    /// succeed whenever total free grid area permits. Leaves `self` unchanged on `Err`.
    pub fn auto_place_all_atomic(
        &mut self,
        mut items: Vec<ItemInstance>,
        reg: &ContentRegistry,
    ) -> Result<(), String> {
        if items.is_empty() {
            return Ok(());
        }
        items.sort_by(|a, b| {
            let (aw, ah) = a.grid_size(reg);
            let (bw, bh) = b.grid_size(reg);
            (bw * bh)
                .cmp(&(aw * ah))
                .then_with(|| bw.max(bh).cmp(&aw.max(ah)))
                .then_with(|| a.instance_id.cmp(&b.instance_id))
        });

        // 1. Try placing into current layout without disturbing existing item positions
        let mut trial = self.clone();
        let mut direct_ok = true;
        for it in items.clone() {
            if trial.auto_place_or_stack_item(it, reg).is_err() {
                direct_ok = false;
                break;
            }
        }
        if direct_ok {
            *self = trial;
            return Ok(());
        }

        // 2. Defragment: repack existing items + incoming items largest-first into a fresh grid
        let mut repacked = InventoryGrid::new(self.width, self.height);
        let mut combined: Vec<ItemInstance> = self
            .placements
            .iter()
            .map(|p| p.item.clone())
            .chain(items)
            .collect();
        combined.sort_by(|a, b| {
            let (aw, ah) = a.grid_size(reg);
            let (bw, bh) = b.grid_size(reg);
            (bw * bh)
                .cmp(&(aw * ah))
                .then_with(|| bw.max(bh).cmp(&aw.max(ah)))
                .then_with(|| a.instance_id.cmp(&b.instance_id))
        });
        for it in combined {
            repacked.auto_place_or_stack_item(it, reg)?;
        }
        *self = repacked;
        Ok(())
    }

    /// Ensures space for a priority item (`w x h`), such as a quest key or the dungeon goal relic.
    /// Defragments first; if still full, evicts the lowest-priority non-quest items so junk loot
    /// can never deadlock quest progression (caller drops evicted items to ground for item conservation).
    pub fn make_room_for_priority_item(
        &mut self,
        w: u8,
        h: u8,
        goal_item_id: &str,
        reg: &ContentRegistry,
    ) -> Vec<ItemInstance> {
        if self.find_first_fit(w, h).is_some() {
            return Vec::new();
        }
        // Try defragmenting without evicting anything first
        let mut repacked = InventoryGrid::new(self.width, self.height);
        let mut existing: Vec<ItemInstance> = self.placements.iter().map(|p| p.item.clone()).collect();
        existing.sort_by(|a, b| {
            let (aw, ah) = a.grid_size(reg);
            let (bw, bh) = b.grid_size(reg);
            (bw * bh)
                .cmp(&(aw * ah))
                .then_with(|| a.instance_id.cmp(&b.instance_id))
        });
        if existing
            .into_iter()
            .all(|it| repacked.auto_place_item(it, reg).is_ok())
            && repacked.find_first_fit(w, h).is_some()
        {
            *self = repacked;
            return Vec::new();
        }

        // Evict lowest-priority non-quest loot until the priority item fits
        let mut evicted = Vec::new();
        while self.find_first_fit(w, h).is_none() {
            let victim_id = self
                .placements
                .iter()
                .filter(|p| p.item.quest_tag.is_none() && p.item.def_id() != goal_item_id)
                .min_by_key(|p| {
                    let is_essential = matches!(
                        p.item.kind,
                        ItemKind::Consumable(_)
                            | ItemKind::Ammo(_)
                            | ItemKind::Weapon(_)
                            | ItemKind::Key(_)
                    );
                    (is_essential, p.w * p.h, p.item.instance_id)
                })
                .map(|p| p.item.instance_id);
            let Some(vid) = victim_id else {
                break;
            };
            if let Some(removed) = self.remove_item(vid) {
                evicted.push(removed);
            } else {
                break;
            }
        }
        evicted
    }

    pub fn remove_item(&mut self, item_id: u64) -> Option<ItemInstance> {
        self.placements
            .iter()
            .position(|p| p.item.instance_id == item_id)
            .map(|idx| self.placements.remove(idx).item)
    }

    pub fn take_all_items(&mut self) -> Vec<ItemInstance> {
        std::mem::take(&mut self.placements)
            .into_iter()
            .map(|p| p.item)
            .collect()
    }

    /// Moves `item_id` to `(to_x, to_y)`, or atomically swaps if exactly 1 item overlaps and fits into the vacated spot (or first fit).
    pub fn move_or_swap_item(&mut self, item_id: u64, to_x: u8, to_y: u8) -> Result<(), String> {
        let idx = self
            .placements
            .iter()
            .position(|p| p.item.instance_id == item_id)
            .ok_or_else(|| "Item not found in backpack.".to_string())?;
        let old_x = self.placements[idx].x;
        let old_y = self.placements[idx].y;
        let w = self.placements[idx].w;
        let h = self.placements[idx].h;

        if (to_x as u16 + w as u16) > self.width as u16
            || (to_y as u16 + h as u16) > self.height as u16
        {
            return Err("Target grid cells are out of bounds.".into());
        }
        let overlaps = self.find_overlapping_items(to_x, to_y, w, h, Some(item_id));
        if overlaps.is_empty() {
            self.placements[idx].x = to_x;
            self.placements[idx].y = to_y;
            return Ok(());
        }
        if overlaps.len() == 1 {
            let other_id = overlaps[0];
            let other_idx = self
                .placements
                .iter()
                .position(|p| p.item.instance_id == other_id)
                .ok_or_else(|| "Overlapping item missing.".to_string())?;
            let other_w = self.placements[other_idx].w;
            let other_h = self.placements[other_idx].h;

            // Temporarily move item_id to (to_x, to_y) and remove other_id to test placement
            let saved = self.placements.clone();
            self.placements[idx].x = to_x;
            self.placements[idx].y = to_y;
            let other_placement = self.placements.remove(other_idx);
            if self.can_place(old_x, old_y, other_w, other_h, None) {
                self.placements.push(GridItemPlacement {
                    item: other_placement.item,
                    x: old_x,
                    y: old_y,
                    w: other_w,
                    h: other_h,
                });
                return Ok(());
            }
            if let Some((fx, fy)) = self.find_first_fit(other_w, other_h) {
                self.placements.push(GridItemPlacement {
                    item: other_placement.item,
                    x: fx,
                    y: fy,
                    w: other_w,
                    h: other_h,
                });
                return Ok(());
            }
            self.placements = saved;
            return Err("Swapped item does not fit into vacated space.".into());
        }
        Err("Multiple items occupy the target cells.".into())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZoneProtectionSummary {
    pub zone: HitZone,
    pub item_name: Option<String>,
    pub armour_class: Option<ArmourClass>,
    pub slash_res: f32,
    pub pierce_res: f32,
    pub blunt_res: f32,
    pub coverage: f32,
    pub blunt_transmission: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Equipment {
    pub main_hand: Option<ItemInstance>,
    pub off_hand: Option<ItemInstance>,
    /// At most one armour item per body zone.
    pub armour: BTreeMap<HitZone, ItemInstance>,
    pub accessories: BTreeMap<AccessorySlot, ItemInstance>,
}

impl Equipment {
    pub fn all_items(&self) -> Vec<&ItemInstance> {
        let mut out = Vec::new();
        if let Some(w) = &self.main_hand {
            out.push(w);
        }
        if let Some(w) = &self.off_hand {
            out.push(w);
        }
        out.extend(self.armour.values());
        out.extend(self.accessories.values());
        out
    }

    pub fn take_all_items(&mut self) -> Vec<ItemInstance> {
        let mut out = Vec::new();
        if let Some(w) = self.main_hand.take() {
            out.push(w);
        }
        if let Some(w) = self.off_hand.take() {
            out.push(w);
        }
        out.extend(std::mem::take(&mut self.armour).into_values());
        out.extend(std::mem::take(&mut self.accessories).into_values());
        out
    }

    pub fn main_weapon_def<'a>(
        &self,
        reg: &'a ContentRegistry,
    ) -> Option<&'a crate::items::WeaponDef> {
        self.main_hand.as_ref().and_then(|inst| match &inst.kind {
            ItemKind::Weapon(id) => reg.weapons.get(id),
            _ => None,
        })
    }

    pub fn off_weapon_def<'a>(
        &self,
        reg: &'a ContentRegistry,
    ) -> Option<&'a crate::items::WeaponDef> {
        self.off_hand.as_ref().and_then(|inst| match &inst.kind {
            ItemKind::Weapon(id) => reg.weapons.get(id),
            _ => None,
        })
    }

    /// Equips `item`, returning any displaced items so the caller conserves all items in inventory.
    pub fn equip_item(
        &mut self,
        item: ItemInstance,
        preferred_slot: Option<EquipSlot>,
        reg: &ContentRegistry,
    ) -> Result<Vec<ItemInstance>, String> {
        let mut displaced = Vec::new();
        match &item.kind {
            ItemKind::Weapon(id) => {
                let def = reg
                    .weapons
                    .get(id)
                    .ok_or_else(|| format!("Unknown weapon '{id}'"))?;
                match def.hand_slot {
                    HandSlot::TwoHand => {
                        displaced.extend(self.main_hand.take());
                        displaced.extend(self.off_hand.take());
                        self.main_hand = Some(item);
                    }
                    HandSlot::MainHand => {
                        displaced.extend(self.main_hand.take());
                        self.main_hand = Some(item);
                    }
                    HandSlot::OffHand => {
                        let main_is_two_hand = self
                            .main_weapon_def(reg)
                            .is_some_and(|m| m.hand_slot == HandSlot::TwoHand);
                        if main_is_two_hand {
                            displaced.extend(self.main_hand.take());
                        }
                        displaced.extend(self.off_hand.take());
                        self.off_hand = Some(item);
                    }
                }
            }
            ItemKind::Consumable(_) => {
                return Err("Consumables cannot be equipped; use them instead.".into());
            }
            ItemKind::Ammo(_) => {
                return Err(
                    "Ammunition is drawn automatically from your pack when firing a ranged weapon."
                        .into(),
                );
            }
            ItemKind::Key(_) => {
                return Err(
                    "Keys are carried in your pack and unlock matching gates automatically.".into(),
                );
            }
            ItemKind::Armour(id) => {
                let def = reg
                    .armour
                    .get(id)
                    .ok_or_else(|| format!("Unknown armour '{id}'"))?;
                if let Some(old) = self.armour.insert(def.zone, item) {
                    displaced.push(old);
                }
            }
            ItemKind::Accessory(id) => {
                let def = reg
                    .accessories
                    .get(id)
                    .ok_or_else(|| format!("Unknown accessory '{id}'"))?;
                let target_slot = match (def.slot_kind, preferred_slot) {
                    (AccessoryKind::Cloak, _) => AccessorySlot::Cloak,
                    (AccessoryKind::Neck, _) => AccessorySlot::Neck,
                    (AccessoryKind::Belt, _) => AccessorySlot::Belt,
                    (AccessoryKind::Focus, _) => AccessorySlot::Focus,
                    (AccessoryKind::Ring, Some(EquipSlot::Accessory(s)))
                        if matches!(s, AccessorySlot::RingLeft | AccessorySlot::RingRight) =>
                    {
                        s
                    }
                    (AccessoryKind::Ring, _) => {
                        if !self.accessories.contains_key(&AccessorySlot::RingLeft) {
                            AccessorySlot::RingLeft
                        } else if !self.accessories.contains_key(&AccessorySlot::RingRight) {
                            AccessorySlot::RingRight
                        } else {
                            AccessorySlot::RingLeft
                        }
                    }
                };
                if let Some(old) = self.accessories.insert(target_slot, item) {
                    displaced.push(old);
                }
            }
        }
        Ok(displaced)
    }

    pub fn unequip_by_id(&mut self, instance_id: u64) -> Option<ItemInstance> {
        if self.main_hand.as_ref().map(|i| i.instance_id) == Some(instance_id) {
            return self.main_hand.take();
        }
        if self.off_hand.as_ref().map(|i| i.instance_id) == Some(instance_id) {
            return self.off_hand.take();
        }
        let zone = self
            .armour
            .iter()
            .find(|(_, v)| v.instance_id == instance_id)
            .map(|(k, _)| *k);
        if let Some(z) = zone {
            return self.armour.remove(&z);
        }
        let acc_slot = self
            .accessories
            .iter()
            .find(|(_, v)| v.instance_id == instance_id)
            .map(|(k, _)| *k);
        if let Some(slot) = acc_slot {
            return self.accessories.remove(&slot);
        }
        None
    }

    /// Sum of all worn accessory modifiers.
    pub fn accessory_totals(&self, reg: &ContentRegistry) -> AccessoryTotals {
        let mut totals = AccessoryTotals::default();
        for inst in self.accessories.values() {
            if let Some(def) = reg.accessories.get(inst.def_id()) {
                totals.add_def(def);
            }
        }
        totals
    }

    /// Effective protection of the single armour item worn in `zone` plus the global accessory ward.
    pub fn zone_summary(&self, zone: HitZone, reg: &ContentRegistry) -> ZoneProtectionSummary {
        let ward = self.accessory_totals(reg);
        let mut sum = ZoneProtectionSummary {
            zone,
            item_name: None,
            armour_class: None,
            slash_res: ward.slash_res as f32,
            pierce_res: ward.pierce_res as f32,
            blunt_res: ward.blunt_res as f32,
            coverage: 0.0,
            blunt_transmission: 0.0,
        };
        if let Some(inst) = self.armour.get(&zone) {
            if let (Some(def), Some(mat)) = (
                reg.armour.get(inst.def_id()),
                reg.materials.get(&inst.material_id),
            ) {
                let df = inst.durability_factor();
                sum.item_name = Some(inst.display_name(reg));
                sum.armour_class = Some(def.armour_class);
                sum.slash_res += def.base_slash_res * mat.slash_mult * df;
                sum.pierce_res += def.base_pierce_res * mat.pierce_mult * df;
                sum.blunt_res += def.base_blunt_res * mat.blunt_mult * df;
                sum.coverage = def.coverage;
                sum.blunt_transmission = def.blunt_transmission;
            }
        }
        sum
    }

    pub fn total_weight_g(&self, reg: &ContentRegistry) -> u32 {
        self.all_items().into_iter().map(|i| i.weight_g(reg)).sum()
    }

    pub fn equipped_armour_weight_g(&self, reg: &ContentRegistry) -> u32 {
        self.armour.values().map(|i| i.weight_g(reg)).sum()
    }

    /// Data-driven Equip-Load tier (`Light`, `Medium`, `Heavy`) derived deterministically
    /// from equipped armour weight and `BlockArmour` skill against `combat.toml` thresholds.
    pub fn equip_load_tier(&self, block_armour_skill: u32, reg: &ContentRegistry) -> EquipLoadTier {
        let raw_g = self.equipped_armour_weight_g(reg) as f32;
        let skill_frac = (block_armour_skill.saturating_sub(20).min(80) as f32) / 80.0;
        let relief = (skill_frac * reg.combat.equip_load_skill_relief_max).clamp(0.0, 0.50);
        let eff_g = (raw_g * (1.0 - relief)).round() as u32;
        if eff_g <= reg.combat.equip_load_light_max_g {
            EquipLoadTier::Light
        } else if eff_g <= reg.combat.equip_load_medium_max_g {
            EquipLoadTier::Medium
        } else {
            EquipLoadTier::Heavy
        }
    }

    pub fn encumbrance_tier(&self, reg: &ContentRegistry) -> &'static str {
        let kg = self.total_weight_g(reg) as f32 / 1000.0;
        if kg < 8.0 {
            "Light"
        } else if kg < 18.0 {
            "Medium"
        } else if kg < 28.0 {
            "Heavy"
        } else {
            "Overburdened"
        }
    }

    /// Counts equipped Mail and Plate pieces (`(mail_count, plate_count)`).
    pub fn heavy_armour_counts(&self, reg: &ContentRegistry) -> (u32, u32) {
        let mut mail = 0u32;
        let mut plate = 0u32;
        for inst in self.armour.values() {
            if let Some(def) = reg.armour.get(inst.def_id()) {
                match def.armour_class {
                    ArmourClass::Mail => mail += 1,
                    ArmourClass::Plate => plate += 1,
                    _ => {}
                }
            }
        }
        (mail, plate)
    }

    /// Armour speed penalty plus encumbrance penalty, scaled for heavy armour (Mail/Plate) by
    /// the wearer's `Block & Armour` skill (untrained users suffer steeper drag).
    pub fn speed_penalty_with_skill(&self, block_armour_skill: u32, reg: &ContentRegistry) -> i32 {
        let heavy_mult = reg.progression.heavy_armour_penalty_mult(block_armour_skill);
        let armour_pen: i32 = self
            .armour
            .values()
            .filter_map(|inst| reg.armour.get(inst.def_id()))
            .map(|def| {
                if matches!(def.armour_class, ArmourClass::Mail | ArmourClass::Plate) {
                    (def.speed_penalty as f32 * heavy_mult).round() as i32
                } else {
                    def.speed_penalty
                }
            })
            .sum();
        let kg = self.total_weight_g(reg) as f32 / 1000.0;
        let base_enc = if kg < 8.0 {
            0
        } else if kg < 18.0 {
            4
        } else if kg < 28.0 {
            10
        } else {
            18
        };
        let (mail, plate) = self.heavy_armour_counts(reg);
        let enc_pen = if mail + plate > 0 {
            (base_enc as f32 * heavy_mult).round() as i32
        } else {
            base_enc
        };
        armour_pen + enc_pen
    }

    /// Armour speed penalty plus encumbrance penalty (using default baseline skill).
    pub fn speed_penalty(&self, reg: &ContentRegistry) -> i32 {
        self.speed_penalty_with_skill(reg.progression.starting_skill, reg)
    }

    pub fn noise_rating(&self, reg: &ContentRegistry) -> i32 {
        let mut total = 0.0f32;
        for inst in self.armour.values() {
            if let (Some(def), Some(mat)) = (
                reg.armour.get(inst.def_id()),
                reg.materials.get(&inst.material_id),
            ) {
                total += def.base_noise as f32 * mat.noise_mult;
            }
        }
        (total.round() as i32 + self.accessory_totals(reg).noise_delta).max(0)
    }

    /// Phase 2 Arcane resonance interference from worn armour materials plus accessory modifiers (percentage points).
    pub fn arcane_interference(&self, reg: &ContentRegistry) -> f32 {
        let mut total = 0.0f32;
        for inst in self.armour.values() {
            if let Some(mat) = reg.materials.get(&inst.material_id) {
                total += mat.arcane_interference * 0.18;
            }
        }
        total += self.accessory_totals(reg).arcane_interference as f32 / 100.0;
        total.clamp(0.0, 0.95)
    }

    pub fn stamina_penalty_with_skill(
        &self,
        block_armour_skill: u32,
        reg: &ContentRegistry,
    ) -> i32 {
        let heavy_mult = reg.progression.heavy_armour_penalty_mult(block_armour_skill);
        self.armour
            .values()
            .filter_map(|inst| reg.armour.get(inst.def_id()))
            .map(|def| {
                if matches!(def.armour_class, ArmourClass::Mail | ArmourClass::Plate) {
                    (def.stamina_penalty as f32 * heavy_mult).round() as i32
                } else {
                    def.stamina_penalty
                }
            })
            .sum()
    }

    pub fn allowed_slots_for_item(
        item: &ItemInstance,
        available_zones: &[HitZone],
        available_sockets: &[EquipSocket],
        reg: &ContentRegistry,
    ) -> Vec<PaperdollSlot> {
        let mut out = Vec::new();
        match &item.kind {
            ItemKind::Weapon(id) => {
                if let Some(def) = reg.weapons.get(id) {
                    match def.hand_slot {
                        HandSlot::MainHand | HandSlot::TwoHand => {
                            if available_sockets.contains(&EquipSocket::MainHand) {
                                out.push(PaperdollSlot::MainHand);
                            }
                        }
                        HandSlot::OffHand => {
                            if available_sockets.contains(&EquipSocket::OffHand) {
                                out.push(PaperdollSlot::OffHand);
                            }
                        }
                    }
                }
            }
            ItemKind::Armour(id) => {
                if let Some(def) = reg.armour.get(id) {
                    if available_zones.contains(&def.zone) {
                        out.push(PaperdollSlot::Armour { zone: def.zone });
                    }
                }
            }
            ItemKind::Accessory(id) => {
                if let Some(def) = reg.accessories.get(id) {
                    const ORDER: [AccessorySlot; 6] = [
                        AccessorySlot::Cloak,
                        AccessorySlot::Neck,
                        AccessorySlot::Belt,
                        AccessorySlot::RingLeft,
                        AccessorySlot::RingRight,
                        AccessorySlot::Focus,
                    ];
                    for slot in ORDER {
                        if slot.accepts(def.slot_kind) && available_sockets.contains(&slot.socket())
                        {
                            out.push(PaperdollSlot::Accessory { slot });
                        }
                    }
                }
            }
            ItemKind::Consumable(_) | ItemKind::Ammo(_) | ItemKind::Key(_) => {}
        }
        out
    }

    pub fn validate_for_anatomy(
        item: &ItemInstance,
        target_slot: Option<PaperdollSlot>,
        available_zones: &[HitZone],
        available_sockets: &[EquipSocket],
        reg: &ContentRegistry,
    ) -> Result<(), String> {
        if item.is_consumable() {
            return Err("Consumables cannot be equipped; use them instead.".into());
        }
        if item.is_ammo() {
            return Err(
                "Ammunition is drawn automatically from your pack when firing a ranged weapon."
                    .into(),
            );
        }
        let allowed = Self::allowed_slots_for_item(item, available_zones, available_sockets, reg);
        if allowed.is_empty() {
            return Err(format!(
                "{} is incompatible with this creature's anatomy.",
                item.display_name(reg)
            ));
        }
        if let Some(target) = target_slot {
            let compatible = match (target, &item.kind) {
                (PaperdollSlot::MainHand, ItemKind::Weapon(id)) => reg
                    .weapons
                    .get(id)
                    .is_some_and(|w| matches!(w.hand_slot, HandSlot::MainHand | HandSlot::TwoHand)),
                (PaperdollSlot::OffHand, ItemKind::Weapon(id)) => reg
                    .weapons
                    .get(id)
                    .is_some_and(|w| w.hand_slot == HandSlot::OffHand),
                (PaperdollSlot::Armour { zone }, ItemKind::Armour(id)) => {
                    reg.armour.get(id).is_some_and(|a| a.zone == zone)
                }
                (PaperdollSlot::Accessory { slot }, ItemKind::Accessory(id)) => reg
                    .accessories
                    .get(id)
                    .is_some_and(|a| slot.accepts(a.slot_kind)),
                _ => false,
            };
            if !compatible || !allowed.contains(&target) {
                return Err(format!(
                    "{} does not fit into that paperdoll slot.",
                    item.display_name(reg)
                ));
            }
        }
        Ok(())
    }

    pub fn unequip_slot(&mut self, slot: PaperdollSlot) -> Option<ItemInstance> {
        match slot {
            PaperdollSlot::MainHand => self.main_hand.take(),
            PaperdollSlot::OffHand => self.off_hand.take(),
            PaperdollSlot::Accessory { slot: acc } => self.accessories.remove(&acc),
            PaperdollSlot::Armour { zone } => self.armour.remove(&zone),
        }
    }
}
