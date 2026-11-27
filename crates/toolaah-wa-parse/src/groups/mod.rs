//! U1.51 (M23): group routing and the wrong-group answer (FR-60, FR-109; 03-hld-channels §1).
//!
//! FR-60: LKS Bullion takes trades, LKS Delivery takes delivery. [`chat_group`] finds the
//! group from `ParseCtx::chat_jid` against the jids the caller passes in [`GroupConfig`];
//! [`route`] checks a command kind against its home group in [`table`]. FR-109: a command
//! in the wrong group gets [`wrong_group_answer`] in the group it came in, with an @mention.
//!
//! The command table and wording in [`table`] are PROVISIONAL, pending Dipen's command
//! words (03-hld-channels §1). On `ParseErr::WrongGroup` or `ParseErr::Unknown` the caller
//! must write nothing; it only sends the answer.

pub mod table;

use toolaah_ports::{ParseCtx, ParseErr};

use table::{CommandKind, Home};

/// The two WA groups (FR-60).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// LKS Bullion: trades (FR-60).
    Bullion,
    /// LKS Delivery: delivery (FR-60).
    Delivery,
}

/// The `chat_jid` of each group, filled by the caller; this unit reads no settings (FR-60).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupConfig {
    /// LKS Bullion `chat_jid` (FR-60).
    pub bullion_jid: String,
    /// LKS Delivery `chat_jid` (FR-60).
    pub delivery_jid: String,
}

impl GroupConfig {
    /// Config from the two group jids (FR-60).
    pub fn new(bullion_jid: &str, delivery_jid: &str) -> Self {
        Self {
            bullion_jid: bullion_jid.to_owned(),
            delivery_jid: delivery_jid.to_owned(),
        }
    }
}

/// The wrong-group answer, sent in the chat the command came in (FR-109).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// Always the incoming `ParseCtx::chat_jid` (FR-109).
    pub chat_jid: String,
    /// `@` and the sender id before its first `@` (FR-109).
    pub mention: String,
    /// The answer text; starts with `mention` and names the home group (FR-109).
    pub text: String,
}

/// The group whose jid exactly equals `ctx.chat_jid`, or `None`; an empty `chat_jid`
/// never matches (FR-60).
pub fn chat_group(ctx: &ParseCtx, config: &GroupConfig) -> Option<Group> {
    let jid = ctx.chat_jid.as_str();
    if jid.is_empty() {
        None
    } else if jid == config.bullion_jid {
        Some(Group::Bullion)
    } else if jid == config.delivery_jid {
        Some(Group::Delivery)
    } else {
        None
    }
}

/// Checks `kind` against the chat's group: `Unknown` when the chat is neither group or
/// the kind has no row, `WrongGroup` when its home is the other group, else the chat's
/// group (FR-60, FR-109).
pub fn route(kind: CommandKind, ctx: &ParseCtx, config: &GroupConfig) -> Result<Group, ParseErr> {
    let chat = chat_group(ctx, config).ok_or(ParseErr::Unknown)?;
    let home = kind.home().ok_or(ParseErr::Unknown)?;
    match (home, chat) {
        (Home::Any, _) | (Home::Bullion, Group::Bullion) | (Home::Delivery, Group::Delivery) => {
            Ok(chat)
        }
        (Home::Bullion, Group::Delivery) | (Home::Delivery, Group::Bullion) => {
            Err(ParseErr::WrongGroup)
        }
    }
}

/// [`route`] by snake_case kind name; a name not in [`table::KINDS`] is `Unknown`, checked
/// after the chat (FR-60, FR-109).
pub fn route_name(name: &str, ctx: &ParseCtx, config: &GroupConfig) -> Result<Group, ParseErr> {
    chat_group(ctx, config).ok_or(ParseErr::Unknown)?;
    let kind = CommandKind::from_name(name).ok_or(ParseErr::Unknown)?;
    route(kind, ctx, config)
}

/// The FR-109 answer for a command whose home is `home`, in `ctx.chat_jid` with an
/// @mention of the sender; `Unknown` for an empty chat jid or sender id (FR-109).
pub fn wrong_group_answer(ctx: &ParseCtx, home: Group) -> Result<Answer, ParseErr> {
    let sender = ctx.sender.as_str();
    let id = sender.split_once('@').map_or(sender, |(id, _)| id);
    if ctx.chat_jid.is_empty() || id.is_empty() {
        return Err(ParseErr::Unknown);
    }
    let mention = format!("@{id}");
    let text = table::wrong_group_text(&mention, home);
    Ok(Answer {
        chat_jid: ctx.chat_jid.clone(),
        mention,
        text,
    })
}
