use serde::{Deserialize, Serialize};

use crate::items::{PatronEffectKind, SkillKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CampaignResolution {
    Combat,
    Diplomacy,
    Stealth,
}

impl CampaignResolution {
    pub fn label(self) -> &'static str {
        match self {
            CampaignResolution::Combat => "Combat — Warlord Varek Slain",
            CampaignResolution::Diplomacy => "Diplomacy — Ironcrown Treaty",
            CampaignResolution::Stealth => "Stealth — Ironcrown Seal",
        }
    }

    pub fn flag(self) -> &'static str {
        match self {
            CampaignResolution::Combat => "campaign_resolution_combat",
            CampaignResolution::Diplomacy => "campaign_resolution_diplomacy",
            CampaignResolution::Stealth => "campaign_resolution_stealth",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum QuestStatus {
    NotStarted,
    Active,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum QuestObjective {
    FetchItem { item_id: String },
    FetchTaggedItem { quest_tag: String },
    ClearSiteBoss { site_id: u32 },
    TalkToSiteNpc { site_id: u32, npc_role: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestDef {
    pub id: String,
    pub title: String,
    pub giver_role: String,
    pub target_item_id: String,
    pub reward_item_id: String,
    pub summary_active: String,
    pub summary_ready: String,
    pub summary_completed: String,
    #[serde(default)]
    pub objective: Option<QuestObjective>,
    #[serde(default)]
    pub source_site_id: Option<u32>,
    #[serde(default)]
    pub target_site_id: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum DialogueCondition {
    QuestStatus {
        quest_id: String,
        status: QuestStatus,
    },
    HasItem {
        item_id: String,
    },
    HasItemAndQuestNotCompleted {
        quest_id: String,
        item_id: String,
    },
    HasQuestTagAndNotCompleted {
        quest_id: String,
        quest_tag: String,
    },
    BossDefeatedAndQuestNotCompleted {
        quest_id: String,
        target_site_id: u32,
    },
    FlagSet {
        flag: String,
    },
    FlagNotSet {
        flag: String,
    },
    SkillAtLeast {
        skill: SkillKind,
        min: u32,
    },
    SpeakerPacified,
    IroncrownResolvedNotCompleted {
        quest_id: String,
    },
    IroncrownResolvedPreContract {
        quest_id: String,
    },
    IroncrownResolvedActive {
        quest_id: String,
    },
    IroncrownResolutionIs {
        resolution: CampaignResolution,
    },
    IroncrownResolved,
    HasPatronEffect {
        effect_id: String,
    },
    LacksPatronEffect {
        effect_id: String,
    },
    HasPatronEffectKind {
        patron_id: String,
        effect_kind: PatronEffectKind,
    },
    BloodlessRecord,
    All {
        conditions: Vec<DialogueCondition>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum DialogueEffect {
    AcceptQuest { quest_id: String },
    CompleteQuest { quest_id: String },
    HealPlayer,
    PaidHeal {
        base_cost: u32,
        #[serde(default)]
        fail_node: Option<String>,
    },
    GiveGold { amount: u32 },
    PayGold {
        amount: u32,
        #[serde(default)]
        fail_node: Option<String>,
        #[serde(default)]
        on_paid: Vec<DialogueEffect>,
    },
    CompleteIroncrownContract {
        quest_id: String,
        base_bounty: u32,
    },
    SettleVillageCrime {
        #[serde(default)]
        return_goods: bool,
        #[serde(default)]
        min_fine: u32,
        #[serde(default)]
        restore_shop: bool,
        #[serde(default)]
        fail_node: Option<String>,
    },
    PacifySpeaker,
    ProvokeSpeaker,
    PacifySpeakerFaction,
    ProvokeSpeakerFaction,
    DismissSpeakerFaction,
    UnlockDoor { door_id: u32 },
    SetFlag { flag: String },
    GiveItem { item_id: String },
    ApplyPatronEffect { effect_id: String },
    RemovePatronEffect { effect_id: String },
    Multiple { effects: Vec<DialogueEffect> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueSkillCheck {
    pub skill: SkillKind,
    pub dc: u32,
    pub fail_node: String,
    #[serde(default)]
    pub fail_effect: Option<Box<DialogueEffect>>,
    #[serde(default)]
    pub leverage_flag: Option<String>,
    #[serde(default)]
    pub leverage_reduction: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueChoiceDef {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub next_node: Option<String>,
    #[serde(default)]
    pub condition: Option<DialogueCondition>,
    #[serde(default)]
    pub effect: Option<DialogueEffect>,
    #[serde(default)]
    pub skill_check: Option<DialogueSkillCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueNodeDef {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub entry_condition: Option<DialogueCondition>,
    #[serde(default)]
    pub choices: Vec<DialogueChoiceDef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueDef {
    pub id: String,
    pub speaker_title: String,
    #[serde(default)]
    pub on_open_flag: Option<String>,
    #[serde(default)]
    pub hail_bark: Option<String>,
    #[serde(default)]
    pub heal_message: Option<String>,
    #[serde(default)]
    pub heal_full_message: Option<String>,
    pub nodes: Vec<DialogueNodeDef>,
}

impl DialogueDef {
    pub fn find_node(&self, node_id: &str) -> Option<&DialogueNodeDef> {
        self.nodes.iter().find(|n| n.id == node_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveDialogue {
    pub npc_id: u64,
    #[serde(default)]
    pub prop_id: Option<u32>,
    pub dialogue_id: String,
    pub node_id: String,
}
