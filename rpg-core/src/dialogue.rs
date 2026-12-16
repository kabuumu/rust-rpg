use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum QuestStatus {
    NotStarted,
    Active,
    Completed,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum DialogueCondition {
    QuestStatus { quest_id: String, status: QuestStatus },
    HasItemAndQuestNotCompleted { quest_id: String, item_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum DialogueEffect {
    AcceptQuest { quest_id: String },
    CompleteQuest { quest_id: String },
    HealPlayer,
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
    pub dialogue_id: String,
    pub node_id: String,
}
