//! Commands on asks and notices.

use super::*;

// ---------------------------------------------------------- ask and notice

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskRaise {
    #[serde(default)]
    pub id: Option<AskId>,
    #[serde(default)]
    pub item: Option<ItemId>,
    // Left out, the calling thread (said by no description: AB-3A's
    // parts and pointer words in the tool's own take its bytes).
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// Only if that member alone decides; else Hive, if any.
    ///
    /// Set, the ask goes straight to that member's
    /// Inbox, even from a thread under a Hive thread, and only that
    /// member answers it; when `to` is the only reason it is the member's,
    /// Hive is not told of it (one that is also a draft, a spend, an ask for
    /// a gate the member decides or a reader's leave to act still reaches
    /// the member raised by Hive, which is told). Name one when only that
    /// person can decide and Hive could not answer for them. Left out, a
    /// thread under Hive asks Hive, which answers it or asks the member
    /// itself; a draft, a spend or an ask for a gate the member decides
    /// still reaches the member, raised by Hive. Any member may answer an
    /// ask that reaches the member with no one named.
    #[serde(default)]
    pub to: Option<MemberId>,
    pub title: String,
    #[serde(default, deserialize_with = "null_as_default")]
    #[schemars(schema_with = "crate::ask::attachments_tool_schema")]
    pub attachments: Vec<Attachment>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub blocking: bool,
    // Its gate. An active standing approval for it may answer the ask at
    // once: it comes back `withdrawn`, naming the rule, which is a yes to
    // go ahead on that rule's terms. No doc comment: `ask_raise` is held to
    // 4 KiB as sent, so `reply_formats`' `ask_parts` says it.
    #[serde(default)]
    pub gate: Option<String>,
    // Its gates, for an ask that covers several of its item's at once
    // (`gate`, if named too, is one of them). No doc comment, as above.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<String>,
    // Said flat and small (`ask::parts_tool_schema`): each kind's whole
    // schema is `reply_formats`' `ask_parts`. A part nested as an ask's row
    // reads it (`{"id", "spec": {"kind", ...}}`) is taken too (B114), but
    // the schema offers the flat shape only.
    #[schemars(schema_with = "crate::ask::parts_tool_schema")]
    pub parts: Vec<NewPart>,
    /// None acts until all required are answered.
    #[serde(default, deserialize_with = "null_as_default")]
    pub together: bool,
    /// For a large ask: why it is asked and what was measured, the plan an
    /// approval sets going, and what was not measured yet.
    #[serde(default, flatten)]
    pub brief: crate::ask::Brief,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "crate::ask::blocks_tool_schema")]
    pub blocks: Vec<crate::blocks::ReviewBlock>,
    // Pinned on it as it is raised, in the same step (`deliverable.pin`
    // changes them later): none of it is kept when one may not be pinned.
    // No doc comment: it would be sent in place of its tool's own words.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "crate::ask::ask_deliverables_tool_schema")]
    pub deliverables: Vec<crate::deliverable::DeliverableRefBlock>,
    /// The files it names by a path where its thread runs, as the hub kept
    /// them with it ([`KeptAskMedia`]): filled by the hub, never by its
    /// caller (whatever a caller sends is dropped), and named as kept when
    /// the record takes it ([`AskRaise::with_kept_media`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_media: Vec<KeptAskMedia>,
    /// The project an ask on no thread and no item is raised in: the hub's
    /// alone (a project View's gated write, `view_contract.prepare`), never
    /// a caller's (whatever one sends there is dropped on the way in, and
    /// the record refuses it from anyone but the hub). Kept there
    /// (`derive::ask_place`), the ask is that project's: in its Inbox, and
    /// never shown outside its walls (a sealed compartment's above all).
    /// Unlike `kept_media` it is the hub's same intent each try, so a
    /// command told again keeps it ([`Command::as_sent`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub project: Option<ProjectId>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

impl AskRaise {
    /// Every gate it names, each once: `gate` first, then `gates` in order.
    pub fn all_gates(&self) -> Vec<&str> {
        crate::ask::each_gate(self.gate.as_deref(), &self.gates)
    }

    /// Whether it names a gate at all, in `gate` or in `gates`.
    pub fn has_gate(&self) -> bool {
        self.gate.is_some() || !self.gates.is_empty()
    }
}

/// A file an ask names by a path where its thread runs, or a wiki's picture
/// it names (`pill-wiki-asset://`), as the hub kept it with the ask when it
/// was raised or updated: so the ask still shows it once it is gone from
/// there. The command keeps what its caller sent (a command told again is
/// the same command, [`Command::as_sent`]); the record names it by the
/// attachment it is kept as.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptAskMedia {
    /// The path, or the wiki picture's link, as the ask names it, trimmed.
    pub path: String,
    /// Named as a small page's (`html_view`) `path`, read as text; else a
    /// piece of media or a file the ask brings.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub page: bool,
    pub attachment: AttachmentId,
    /// Its file's name.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Its type, as its bytes say.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub mime: String,
}

/// Every place an ask names a piece of media, a small page or a file it
/// brings: its own blocks, each part's and each option's of a choice, and a
/// comparison's items within any of them.
pub struct AskFilesMut<'a> {
    pub media: Vec<&'a mut crate::blocks::ReviewMedia>,
    pub pages: Vec<&'a mut crate::blocks::ReviewHtml>,
    pub attachments: Vec<&'a mut Attachment>,
}

/// What an ask names of what the hub keeps, as it names each (trimmed),
/// each once, in order ([`AskFilesMut::kept_refs`]): for the hub to check
/// that it keeps them, and that whoever sends the ask may show them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AskKeptRefs {
    /// `sha256:` pictures (`picture.upload`).
    pub pictures: Vec<String>,
    /// Kept files: `pill-att://`, or the bare `att_…` a picture or a file
    /// the ask brings may name one by ([`bare_kept_file`]).
    pub attachments: Vec<String>,
    /// Wikis' pictures, `pill-wiki-asset://was_…`.
    pub wiki_assets: Vec<String>,
}

impl AskKeptRefs {
    pub fn is_empty(&self) -> bool {
        self.pictures.is_empty() && self.attachments.is_empty() && self.wiki_assets.is_empty()
    }

    fn add(&mut self, at: &str) {
        let at = at.trim();
        let starts = |scheme: &str| at.get(..scheme.len()).is_some_and(|head| head.eq_ignore_ascii_case(scheme));
        let named = if starts("sha256:") {
            &mut self.pictures
        } else if starts("pill-att:") {
            &mut self.attachments
        } else if crate::wiki::wiki_asset_of_uri(at).is_some() {
            &mut self.wiki_assets
        } else {
            return;
        };
        if !named.iter().any(|known| known == at) {
            named.push(at.to_owned());
        }
    }

    /// As [`AskKeptRefs::add`], for a picture or a file the ask brings,
    /// which may name a kept file by its id alone.
    fn add_brought(&mut self, at: &str) {
        if !bare_kept_file(at) {
            return self.add(at);
        }
        let at = at.trim();
        if !self.attachments.iter().any(|known| known == at) {
            self.attachments.push(at.to_owned());
        }
    }
}

impl<'a> AskFilesMut<'a> {
    /// `parts`: each part's blocks, and its kind (a choice's options hold
    /// blocks too).
    fn of(blocks: impl IntoIterator<Item = &'a mut crate::blocks::ReviewBlock>, parts: impl IntoIterator<Item = (&'a mut Vec<crate::blocks::ReviewBlock>, &'a mut crate::ask::PartSpec)>, attachments: impl IntoIterator<Item = &'a mut Attachment>) -> AskFilesMut<'a> {
        let mut found = AskFilesMut { media: Vec::new(), pages: Vec::new(), attachments: attachments.into_iter().collect() };
        let mut all: Vec<&'a mut crate::blocks::ReviewBlock> = blocks.into_iter().collect();
        for (blocks, spec) in parts {
            all.extend(blocks.iter_mut());
            if let crate::ask::PartSpec::Choice { options, .. } = spec {
                for option in options {
                    all.extend(option.blocks.iter_mut());
                }
            }
        }
        for block in all {
            found.block(block);
        }
        found
    }

    fn block(&mut self, block: &'a mut crate::blocks::ReviewBlock) {
        use crate::blocks::ReviewBlock;
        match block {
            ReviewBlock::Media(media) => self.media.push(media),
            ReviewBlock::Gallery(gallery) => self.media.extend(gallery.items.iter_mut()),
            ReviewBlock::HtmlView(page) => self.pages.push(page),
            ReviewBlock::Compare(compare) => {
                for item in &mut compare.items {
                    self.block(&mut item.block);
                }
            }
            _ => {}
        }
    }

    /// Each place a path where its thread runs is named, as a [`KeptAskMedia`]
    /// would name it (`path`, `page`), with the type the ask said of it
    /// there (a block's `mime`, a file's `media_type`).
    pub fn named(&self) -> Vec<(String, bool, Option<String>)> {
        let mut named = Vec::new();
        let said = |s: &str| Some(s.trim()).filter(|s| !s.is_empty()).map(str::to_owned);
        for media in &self.media {
            if names_thread_file(&media.src) {
                named.push((media.src.trim().to_owned(), false, said(&media.mime)));
            }
        }
        for page in &self.pages {
            // Its `html` given too: the ask's own checks refuse it.
            if page.html.trim().is_empty() && names_thread_file(&page.path) {
                named.push((page.path.trim().to_owned(), true, None));
            }
        }
        for attachment in &self.attachments {
            match &**attachment {
                Attachment::Picture { at } if brings_thread_file(at) => named.push((at.trim().to_owned(), false, None)),
                Attachment::File { at, media_type, .. } if brings_thread_file(at) => named.push((at.trim().to_owned(), false, media_type.as_deref().and_then(said))),
                _ => {}
            }
        }
        named
    }

    /// What it names of what the hub keeps already, wherever an ask names a
    /// file ([`AskKeptRefs`]).
    pub fn kept_refs(&self) -> AskKeptRefs {
        let mut refs = AskKeptRefs::default();
        self.media.iter().for_each(|media| refs.add(&media.src));
        self.pages.iter().for_each(|page| refs.add(&page.path));
        for attachment in &self.attachments {
            if let Attachment::Picture { at } | Attachment::File { at, .. } = &**attachment {
                refs.add_brought(at);
            }
        }
        refs
    }

    /// Each path or wiki picture that was kept ([`KeptAskMedia`]), named as
    /// the attachment it is kept as. A piece of media: its kind told while its name still says
    /// it, its type filled from its bytes where it said none, and, with no
    /// title and no caption, its file's name as its title (so two untitled
    /// screenshots are never called the same). A picture it brings becomes
    /// the file it is, named and typed. A file it brings: its type and name
    /// where it said none. A small page: its `path`. Nothing else changes.
    pub fn name_kept(self, kept: &[KeptAskMedia]) {
        if kept.is_empty() {
            return;
        }
        let find = |at: &str, page: bool| kept.iter().find(|k| k.page == page && k.path == at.trim());
        let at_of = |k: &KeptAskMedia| format!("pill-att://{}", k.attachment);
        let line = |name: &str| name.chars().filter(|c| !c.is_control()).take(crate::ask::BRIEF_LINE_MOST).collect::<String>();
        for media in self.media {
            if !kept_anew(&media.src) {
                continue;
            }
            let Some(k) = find(&media.src, false) else { continue };
            let kind = media.kind_of().or_else(|| crate::blocks::media_kind_of_type(&k.mime));
            media.media_kind = media.media_kind.or(kind);
            if media.mime.trim().is_empty() {
                media.mime = k.mime.clone();
            }
            if media.title.trim().is_empty() && media.caption.trim().is_empty() && !k.name.trim().is_empty() {
                media.title = line(&k.name);
            }
            media.src = at_of(k);
        }
        for page in self.pages {
            if !page.html.trim().is_empty() || !names_thread_file(&page.path) {
                continue;
            }
            if let Some(k) = find(&page.path, true) {
                page.path = at_of(k);
            }
        }
        let typed = |mime: &str| Some(mime.to_owned()).filter(|m| !m.is_empty() && m.len() <= crate::ask::MEDIA_TYPE_MOST);
        for attachment in self.attachments {
            // A picture it brings: the file it is kept as, by its name.
            let picture = match &*attachment {
                Attachment::Picture { at } if brought_anew(at) => find(at, false),
                _ => None,
            };
            if let Some(k) = picture {
                *attachment = Attachment::File { at: at_of(k), title: line(&k.name), note: String::new(), media_type: typed(&k.mime) };
                continue;
            }
            match attachment {
                Attachment::File { at, title, media_type, .. } if brought_anew(at) => {
                    let Some(k) = find(at, false) else { continue };
                    if media_type.is_none() {
                        *media_type = typed(&k.mime);
                    }
                    if title.trim().is_empty() {
                        *title = line(&k.name);
                    }
                    *at = at_of(k);
                }
                _ => {}
            }
        }
    }
}

/// Whether what an ask's `src` or `at` names is kept anew with the ask, as
/// an attachment of its own: a file where its thread runs, or a wiki's
/// picture (which its wiki may let go of, and no ask reads by its link).
fn kept_anew(at: &str) -> bool {
    names_thread_file(at) || crate::wiki::wiki_asset_of_uri(at).is_some()
}

/// Whether the `at` of a picture or a file an ask brings is a kept file's
/// id alone (`att_…`, exactly as the hub writes it): the app shows it as
/// the kept file it is (`imageRef`), so it is checked as one, never read
/// as a path. A block's `src` or `path` written so is a path, to the app
/// too.
fn bare_kept_file(at: &str) -> bool {
    let at = at.trim();
    AttachmentId::parse(at).is_ok_and(|id| id.as_str() == at)
}

/// [`names_thread_file`], for a picture or a file an ask brings.
fn brings_thread_file(at: &str) -> bool {
    !bare_kept_file(at) && names_thread_file(at)
}

/// [`kept_anew`], for a picture or a file an ask brings.
fn brought_anew(at: &str) -> bool {
    !bare_kept_file(at) && kept_anew(at)
}

/// Whether an ask's `src` or `at` names a file where its thread runs: not a
/// picture or a file the hub keeps (`sha256:`, `pill-att://`, a wiki's
/// `pill-wiki-asset://was_…` or its bare `was_…`), and no web
/// address or other `scheme:` (`file://` included: shown as a card that
/// opens it where it is, never kept), which the ask's own checks refuse.
pub fn names_thread_file(at: &str) -> bool {
    let at = at.trim();
    if at.is_empty() || at.starts_with("sha256:") || at.starts_with("pill-att://") || at.starts_with("//") || crate::wiki::wiki_asset_of_uri(at).is_some() {
        return false;
    }
    !matches!(at.split_once(':'), Some((head, _)) if head.len() > 1 && head.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')))
}

impl AskRaise {
    /// Every place it names a file ([`AskFilesMut`]).
    pub fn files_mut(&mut self) -> AskFilesMut<'_> {
        AskFilesMut::of(self.blocks.iter_mut(), self.parts.iter_mut().map(|part| (&mut part.blocks, &mut part.spec)), self.attachments.iter_mut())
    }

    /// As the record takes it: each path the hub kept named as the
    /// attachment it is kept as ([`AskFilesMut::name_kept`]).
    pub fn with_kept_media(&self) -> std::borrow::Cow<'_, AskRaise> {
        if self.kept_media.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut named = self.clone();
        let kept = std::mem::take(&mut named.kept_media);
        named.files_mut().name_kept(&kept);
        std::borrow::Cow::Owned(named)
    }
}

impl crate::ask::Ask {
    /// Every place it shows a file, as the record holds it
    /// ([`AskFilesMut`]): never its words (a title, a reason, a quote, a
    /// link), whatever they name.
    pub fn files_mut(&mut self) -> AskFilesMut<'_> {
        AskFilesMut::of(self.blocks.iter_mut(), self.parts.iter_mut().map(|part| (&mut part.blocks, &mut part.spec)), self.attachments.iter_mut())
    }
}

impl AskUpdate {
    /// Every place it names a file ([`AskFilesMut`]): its blocks, and the
    /// parts it adds or rewrites.
    pub fn files_mut(&mut self) -> AskFilesMut<'_> {
        AskFilesMut::of(self.blocks.iter_mut().flatten(), self.add_parts.iter_mut().chain(self.replace_parts.iter_mut()).map(|part| (&mut part.blocks, &mut part.spec)), std::iter::empty())
    }

    /// As the record takes it, as [`AskRaise::with_kept_media`].
    pub fn with_kept_media(&self) -> std::borrow::Cow<'_, AskUpdate> {
        if self.kept_media.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut named = self.clone();
        let kept = std::mem::take(&mut named.kept_media);
        named.files_mut().name_kept(&kept);
        std::borrow::Cow::Owned(named)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskAnswer {
    pub ask: AskId,
    /// The part's id within the ask.
    pub part: String,
    pub value: AnswerValue,
    /// Words given with the answer, kept on it: why that option, what to
    /// keep to. Not for a private value.
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    /// Through which client or channel.
    #[serde(default, deserialize_with = "null_as_default")]
    pub through: String,
    /// The ask's revision as it was read: refused if the part was rewritten since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_rev: Option<Revision>,
    /// The hub's whole record of each file the asker is handed with this
    /// answer: those it uploads, and those parts of its asks answered
    /// before uploaded. Filled by the hub, never by its caller (whatever a
    /// caller sends is dropped); the ask keeps only what shows each file
    /// ([`crate::StoredFile`]), so this is how the asker gets where each is
    /// kept.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_files: Vec<crate::assistant::AttachmentMeta>,
    /// Ids from `attachment.upload` attached to the note.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub note_files: Vec<AttachmentId>,
    /// What the hub kept of each of `note_files`, in their order: filled
    /// by the hub, never by its caller (whatever a caller sends is
    /// dropped). The hub's whole record of each rides in `kept_files`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub note_stored: Vec<crate::ask::StoredFile>,
    /// Pill things the note points at.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<crate::attach::RefSent>")]
    pub note_refs: Vec<crate::attach::Reference>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OneAnswer {
    pub ask: AskId,
    pub part: String,
    pub value: AnswerValue,
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_rev: Option<Revision>,
    /// Ids from `attachment.upload` attached to the note.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub note_files: Vec<AttachmentId>,
    /// What the hub kept of each of `note_files`, in their order: filled
    /// by the hub, never by its caller (whatever a caller sends is
    /// dropped). The hub's whole record of each rides in `kept_files`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub note_stored: Vec<crate::ask::StoredFile>,
    /// Pill things the note points at.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<crate::attach::RefSent>")]
    pub note_refs: Vec<crate::attach::Reference>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskAnswerMany {
    pub answers: Vec<OneAnswer>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub through: String,
    /// The hub's whole record of each file the asker is handed with this
    /// answer: those it uploads, and those parts of its asks answered
    /// before uploaded. Filled by the hub, never by its caller (whatever a
    /// caller sends is dropped); the ask keeps only what shows each file
    /// ([`crate::StoredFile`]), so this is how the asker gets where each is
    /// kept.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_files: Vec<crate::assistant::AttachmentMeta>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskTakeBack {
    pub ask: AskId,
    pub part: String,
}

/// An open ask changed by its asker while it waits: its title, brief or
/// blocks, and parts added, rewritten or taken out, none of them answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskUpdate {
    pub ask: AskId,
    /// What changed and why, in plain words, for the person answering.
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "update_brief_schema")]
    pub brief: Option<crate::ask::Brief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks: Option<Vec<crate::blocks::ReviewBlock>>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "update_parts_schema")]
    pub add_parts: Vec<NewPart>,
    /// Each names the unanswered part it replaces by `id`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "update_parts_schema")]
    pub replace_parts: Vec<NewPart>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub remove_parts: Vec<String>,
    /// The files its blocks and parts name by a path where its thread runs,
    /// as the hub kept them: as [`AskRaise::kept_media`].
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_media: Vec<KeptAskMedia>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

// `ask_update` takes parts and a brief exactly as `ask_raise` does: its
// schema names them rather than repeating that tool's whole part schema.
fn update_parts_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "array", "items": { "type": "object", "description": "A part as ask_raise takes one." } })
}

fn update_brief_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "object", "description": "The whole new brief, as an object: context (a thread's, read cold), figures, plan, not_measured." })
}

/// The one message a merged `To send` ask is sent as.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskCombine {
    pub ask: AskId,
    /// Empty: each draft's own text again.
    pub text: String,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// A part in the member's own words, before it is answered: a draft's
/// messages (the yes then sends exactly these, as one message or several in
/// order), or what a proposal would make (`patch`), the yes then making
/// exactly that.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskEdit {
    pub ask: AskId,
    /// The part's id within the ask.
    pub part: String,
    /// A draft's messages, in order: one for a single message. Never with
    /// `patch`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<String>,
    /// What changes, by kind of part: a draft's messages, or a proposal's
    /// fields. Never with `messages`. A proposal's is the member's alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<AskEditPatch>,
    /// The ask's revision as read: refused if the part was rewritten since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_rev: Option<Revision>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// What `ask.edit` changes in a part: typed and allow-listed, so no command
/// is ever written through it, only fields a person reads in Inbox.
// Read once per call and never kept as a row: boxing its larger variants
// would only change how it is built, never what is sent.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AskEditPatch {
    /// A draft's messages, as `messages` says them.
    Draft {
        messages: Vec<String>,
    },
    /// A `change` part's proposal: its plain words after (`after`, for a
    /// rule's change raised with `ask.raise`), or its fields (`proposal`).
    Change {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proposal: Option<ProposalPatch>,
    },
    /// An outward draft's recipients, subject and body, each given whole
    /// (left out, it stays), and attachments taken out by their place in
    /// its list (from 0): never one added, nor any id named.
    OutwardDraft {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cc: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remove_attachments: Option<Vec<usize>>,
    },
}

/// The fields of a proposal a member may change before saying yes. Each
/// left out stays as proposed. Never an id, a scope, what a role picks up
/// or may use, nor a routine's programs.
// Read once per call and never kept as a row: boxing its larger variants
// would only change how it is built, never what is sent.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProposalPatch {
    /// A rule's words: a rule's change, `rule.add` or `rule.edit`.
    Rule { text: String },
    /// A proposed outcome's title and first statement.
    Outcome {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        statement: Option<String>,
    },
    /// A new role (`role.create`) or a role's change (`role.update`).
    Role {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<RoleModel>,
        /// No model: the role's job is off until one is set.
        #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
        clear_model: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at_once: Option<u32>,
        /// No limit on how many run at once.
        #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
        clear_at_once: bool,
        /// When to use it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// A proposed routine's words and model: never its programs.
    Routine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// What its run is told to do.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<RoleModel>,
        #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
        clear_model: bool,
    },
    /// A new project (`project.create`): its name, icon and team's models.
    ProjectCreate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Set, `null` to clear, or left out.
        #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
        icon: Option<Option<Icon>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hive: Option<RoleModel>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workhorse: Option<RoleModel>,
    },
    /// A whole project's setup (`project.propose`).
    ProjectSetup(ProjectSetupPatch),
}

/// A proposed project's setup as the member edits it: each field given is
/// the new value whole, each left out stays as proposed. What the agent
/// hands its setup discussion (`metadata`) is the agent's, never edited.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetupPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Set, `null` to clear, or left out.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub icon: Option<Option<Icon>>,
    /// Set, `null` for the workspace's default, or left out.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub hive: Option<Option<ProposedRoleModel>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub workhorse: Option<Option<ProposedRoleModel>>,
}

impl ProjectSetupPatch {
    /// The setup with this patch on it: each field given replaces it.
    pub fn applied_to(&self, setup: &ProjectSetup) -> ProjectSetup {
        let mut next = setup.clone();
        if let Some(name) = &self.name {
            next.name = name.clone();
        }
        if let Some(icon) = &self.icon {
            next.icon = icon.clone();
        }
        if let Some(hive) = &self.hive {
            next.hive = hive.clone();
        }
        if let Some(workhorse) = &self.workhorse {
            next.workhorse = workhorse.clone();
        }
        next
    }
}

/// Takes merged drafts back out of an ask, each into its own ask. The first
/// draft, the one the ask was raised with, always stays, and so does one
/// whose thread was removed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskSplit {
    pub ask: AskId,
    /// The part to take out: never the first, nor one whose thread was
    /// removed. Left out, every other part.
    #[serde(default)]
    pub part: Option<String>,
}

/// An open ask raised to Hive (`for_hive`) passed on to the member's
/// Inbox by a Hive thread of its project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskEscalate {
    pub ask: AskId,
    /// The member it is for, who alone answers it. Left out: as raised.
    #[serde(default)]
    pub to: Option<MemberId>,
    /// Why, for the member.
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// Withdraws an open ask: by the thread that raised it, a thread that started that thread, the Hive of that thread's project, the owner's assistant thread, or a member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskWithdraw {
    pub ask: AskId,
    /// Why, for whoever reads it.
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    /// The hub's whole record of each file attached to the note, handed to
    /// the threads that asked. Filled by the hub, never by its caller
    /// (whatever a caller sends is dropped); the ask keeps only what shows
    /// each file ([`crate::StoredFile`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_files: Vec<crate::assistant::AttachmentMeta>,
    /// Ids from `attachment.upload` attached to the note.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub note_files: Vec<AttachmentId>,
    /// What the hub kept of each of `note_files`, in their order: filled
    /// by the hub, never by its caller (whatever a caller sends is
    /// dropped). The hub's whole record of each rides in `kept_files`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub note_stored: Vec<crate::ask::StoredFile>,
    /// Pill things the note points at.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<crate::attach::RefSent>")]
    pub note_refs: Vec<crate::attach::Reference>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// The most notices one `notice.post` withdraws as superseded.
pub const NOTICE_SUPERSEDES_MOST: usize = 32;

/// The most web links one notice carries (`NoticePost::links`).
pub const NOTICE_LINKS_MOST: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoticePost {
    #[serde(default)]
    pub id: Option<NoticeId>,
    pub text: String,
    /// A repeat with the same key is dropped.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// Active notices this one replaces or makes stale (at most 32; yours, your helpers' or your threads'): withdrawn with it, so only the latest stays in the Inbox.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub supersedes: Vec<NoticeId>,
    /// Web pages it points at (at most 12; `https://` or `http://`), drawn as links under its text.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<crate::blocks::ReviewLink>,
    // Pinned on it as it is posted, in the same step (`deliverable.pin`
    // changes them later): nothing is posted, and nothing superseded, when
    // one may not be pinned. No doc comment, as `AskRaise::deliverables`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "crate::ask::deliverables_tool_schema")]
    pub deliverables: Vec<crate::deliverable::DeliverableRefBlock>,
}

/// A notice dismissed: marked past, as an aged one is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoticeDismiss {
    pub notice: NoticeId,
}

/// Withdraws a notice gone stale: by the thread that posted it, a thread
/// that started that thread, the Hive of that thread's project, the
/// owner's assistant thread, or a member; never by another thread when the
/// member or the hub posted it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoticeWithdraw {
    pub notice: NoticeId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
}
