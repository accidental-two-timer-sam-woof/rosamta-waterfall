//! `Planner` on `MemFs`: target sets, record matching by location, the
//! §5.11 tables on real observations, choices, ordering, and the memory
//! budget (SDS §4.12).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use rosamta_core::config::{
    EffectiveConfig, EnabledOutputs, OutputDefinition, OutputKind, Ownership, PlatformTargets,
    SourceSpec,
};
use rosamta_core::diag::{
    Checked, DiagCode, Diagnostics, Located, Origin, Severity, SourceLocation, codes,
};
use rosamta_core::host::{HostContext, Platform};
use rosamta_core::layout::{Layout, Reserved};
use rosamta_core::name::{OutputName, Permissions};
use rosamta_core::path::{HomePath, RawPath, SourceRelPath};
use rosamta_core::plan::{
    Action, ApplyPlan, Choice, Choices, Disposition, DriftChoice, ItemOrigin, PlanBudget,
    PlanInput, PlanItem, Planner, RecordChange, RetainReason, Selector, TargetSet,
};
use rosamta_core::ports::{
    EntryKind, EntryState, FsErrorKind, FsObserve, Observation, OtherKind, PersistentId, Sha256,
};
use rosamta_core::state::{ComparisonMetadata, LoadedState, ManagedOutputRecord, StateFile};
use rosamta_core::template::{
    HostValues, LoadedSource, RenderLimits, TemplateEngine, TemplateText, TemplateValues,
};
use rosamta_testkit::MemFs;

const STATE_DIR: &str = ".local/state/rosamta";

fn p(text: &str) -> HomePath {
    HomePath::parse(text).unwrap()
}

fn name(text: &str) -> OutputName {
    text.parse().unwrap()
}

fn at() -> SourceLocation {
    SourceLocation::new(Origin::Builtin("builtin:test"))
}

fn host(platform: Platform) -> HostContext {
    let home = match platform {
        Platform::Windows => r"C:\Users\u",
        Platform::Linux | Platform::Macos => "/home/u",
    };
    HostContext::new(platform, "box".to_owned(), PathBuf::from(home), Vec::new())
}

fn layout() -> Layout {
    Layout::new(
        p(".local/share/rosamta"),
        p(".config/rosamta"),
        p(STATE_DIR),
    )
    .unwrap()
}

fn meta(content: &[u8], mode: Option<u16>) -> ComparisonMetadata {
    ComparisonMetadata {
        sha256: Sha256::digest(content),
        mode: mode.map(|m| Permissions::new(m).unwrap()),
    }
}

/// An output declaration with a verbatim source.
fn output(out: &str, target: &str) -> OutputDefinition {
    OutputDefinition {
        name: name(out),
        kind: OutputKind::User,
        declared_at: at(),
        source: Located::new(
            SourceSpec::Verbatim(SourceRelPath::parse(&format!("files/{out}")).unwrap()),
            at(),
        ),
        targets: PlatformTargets::new(
            Some(Located::new(RawPath::parse(target).unwrap(), at())),
            Some(Located::new(RawPath::parse(target).unwrap(), at())),
            Some(Located::new(RawPath::parse(target).unwrap(), at())),
        ),
        ownership: Located::new(Ownership::Full, at()),
        permissions: None,
        takeover: Located::new(false, at()),
    }
}

fn template(text: &str) -> LoadedSource {
    template_with(text, RenderLimits::default())
}

fn template_with(text: &str, limits: RenderLimits) -> LoadedSource {
    let engine = TemplateEngine::new(limits);
    let compiled = engine
        .compile(
            TemplateText {
                origin: Origin::Builtin("builtin:test"),
                text: text.to_owned(),
                observation: None,
            },
            &mut Diagnostics::new(),
        )
        .unwrap();
    LoadedSource::Template(compiled)
}

fn verbatim(bytes: &[u8]) -> LoadedSource {
    LoadedSource::verbatim_for_tests(
        bytes.to_vec(),
        Observation::missing_for_tests(p(".local/share/rosamta/files/x"), vec![]),
    )
}

fn values() -> TemplateValues {
    TemplateValues::for_tests(
        BTreeMap::new(),
        HostValues {
            os: Platform::Linux,
            hostname: "box".to_owned(),
            tags: Default::default(),
        },
    )
}

/// A record whose parent is the current parent of `target` in `fs`.
fn record(fs: &MemFs, out: &str, target: &str, o: &[u8], d: &[u8]) -> ManagedOutputRecord {
    let at = p(target);
    let parent = match at.parent() {
        Some(parent) => fs
            .file_id(parent.as_str())
            .map(|id| id.persistent())
            .unwrap_or(PersistentId {
                volume: None,
                file: 999_999,
            }),
        None => fs.home_id(),
    };
    ManagedOutputRecord {
        output: name(out),
        target: at,
        parent,
        observed: meta(o, None),
        desired: meta(d, None),
        forget_pending: false,
    }
}

/// Everything `plan` reads, built step by step.
struct Fixture {
    host: HostContext,
    layout: Layout,
    outputs: Vec<OutputDefinition>,
    enabled: Vec<OutputName>,
    sources: BTreeMap<OutputName, LoadedSource>,
    records: Vec<ManagedOutputRecord>,
    choices: Choices,
    keep_current: bool,
    budget: PlanBudget,
}

impl Fixture {
    fn new() -> Self {
        Self {
            host: host(Platform::Linux),
            layout: layout(),
            outputs: Vec::new(),
            enabled: Vec::new(),
            sources: BTreeMap::new(),
            records: Vec::new(),
            choices: Choices::default(),
            keep_current: false,
            budget: PlanBudget::default(),
        }
    }

    /// An enabled output with a verbatim source.
    fn enable(mut self, def: OutputDefinition, source: LoadedSource) -> Self {
        self.enabled.push(def.name.clone());
        self.sources.insert(def.name.clone(), source);
        self.outputs.push(def);
        self
    }

    /// Declared in the manifest but not enabled.
    fn declare(mut self, def: OutputDefinition) -> Self {
        self.outputs.push(def);
        self
    }

    fn record(mut self, r: ManagedOutputRecord) -> Self {
        self.records.push(r);
        self
    }

    fn drift(mut self, selector: Selector, choice: DriftChoice) -> Self {
        self.choices.drift.push((selector, choice));
        self
    }

    fn delete_modified(mut self, selector: Selector) -> Self {
        self.choices.delete_modified.push(selector);
        self
    }

    fn config(&self) -> (EffectiveConfig, EnabledOutputs) {
        let mut builder = EffectiveConfig::builder();
        for def in &self.outputs {
            builder = builder.output(def.clone());
        }
        let enabled =
            EnabledOutputs::new(self.enabled.iter().map(|n| (n.clone(), vec![0])).collect());
        (builder.build(), enabled)
    }

    fn state(&self) -> LoadedState {
        let mut file = StateFile::default();
        for r in &self.records {
            file.put(r.clone());
        }
        LoadedState {
            file,
            observation: Observation::missing_for_tests(
                p(&format!("{STATE_DIR}/state.json")),
                vec![],
            ),
        }
    }

    fn targets(&self, fs: &dyn FsObserve) -> TargetSet {
        let (config, enabled) = self.config();
        Planner::new(fs, &self.host, &self.layout).targets(&config, &enabled)
    }

    fn run(&self, fs: &dyn FsObserve) -> (Checked<ApplyPlan>, Diagnostics) {
        let (config, enabled) = self.config();
        let planner = Planner::new(fs, &self.host, &self.layout);
        let targets = planner.targets(&config, &enabled);
        let state = self.state();
        let values = values();
        let input = PlanInput {
            config: &config,
            enabled: &enabled,
            sources: &self.sources,
            values: &values,
            state: &state,
            targets: &targets,
            choices: &self.choices,
            keep_current: self.keep_current,
        };
        let mut diags = Diagnostics::new();
        let plan = planner.plan(&input, &self.budget, &mut diags);
        (plan, diags)
    }

    fn plan(&self, fs: &dyn FsObserve) -> (ApplyPlan, Diagnostics) {
        let (plan, diags) = self.run(fs);
        match plan {
            Ok(plan) => (plan, diags),
            Err(_) => panic!("plan failed: {:?}", diags.iter().collect::<Vec<_>>()),
        }
    }

    fn fails_with(&self, fs: &dyn FsObserve, code: DiagCode) -> Diagnostics {
        let (plan, diags) = self.run(fs);
        assert!(plan.is_err(), "expected {code:?}");
        assert!(
            diags.contains(code),
            "{:?}",
            diags.iter().collect::<Vec<_>>()
        );
        diags
    }
}

fn only(plan: &ApplyPlan) -> &PlanItem {
    assert_eq!(plan.items().len(), 1, "{:#?}", plan.items());
    &plan.items()[0]
}

fn put(o: ComparisonMetadata, d: ComparisonMetadata) -> RecordChange {
    RecordChange::Put {
        observed: o,
        desired: d,
    }
}

fn path_selector(text: &str) -> Selector {
    Selector::Path(Located::new(p(text), at()))
}

fn warnings(diags: &Diagnostics) -> Vec<DiagCode> {
    diags
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .map(|d| d.code)
        .collect()
}

// Targets.

#[test]
fn targets_list_enabled_outputs_with_a_target_on_this_platform() {
    let fs = MemFs::new();
    fs.mkdir(".config");
    fs.symlink("linked", "/elsewhere");
    let mut linux_only = output("linux-only", "~/.linux");
    linux_only.targets = PlatformTargets::new(
        Some(Located::new(RawPath::parse("~/.linux").unwrap(), at())),
        None,
        None,
    );
    let unexpandable = output("unexpandable", "${UNSET_VARIABLE}/x");
    let fixture = Fixture::new()
        .enable(output("app", "~/.config/app.conf"), verbatim(b"a"))
        .enable(output("behind-link", "~/linked/app.conf"), verbatim(b"a"))
        .enable(linux_only, verbatim(b"a"))
        .enable(unexpandable, verbatim(b"a"))
        .declare(output("disabled", "~/.disabled"));

    let set = fixture.targets(&fs);
    let listed: Vec<(&str, &str)> = set
        .entries
        .iter()
        .map(|e| (e.output.as_str(), e.path.as_str()))
        .collect();
    assert_eq!(
        listed,
        vec![
            ("app", ".config/app.conf"),
            ("behind-link", "linked/app.conf"),
            ("linux-only", ".linux"),
        ]
    );
    assert_eq!(set.entries[0].key, fs.location_key(&p(".config/app.conf")));
    assert_eq!(set.entries[0].declared_at, at());
    assert!(matches!(
        set.entries[1].key,
        Err(ref e) if matches!(e.kind, FsErrorKind::LinkInPath { .. })
    ));

    let mut on_macos = Fixture::new().enable(
        {
            let mut def = output("linux-only", "~/.linux");
            def.targets = PlatformTargets::new(
                Some(Located::new(RawPath::parse("~/.linux").unwrap(), at())),
                None,
                None,
            );
            def
        },
        verbatim(b"a"),
    );
    on_macos.host = host(Platform::Macos);
    assert!(on_macos.targets(&fs).entries.is_empty());
}

#[test]
fn targets_include_broken_outputs_and_reserved_directories() {
    let fs = MemFs::new();
    fs.mkdir(STATE_DIR);
    let broken = PlatformTargets::new(
        Some(Located::new(RawPath::parse("~/.broken").unwrap(), at())),
        None,
        None,
    );
    let config = EffectiveConfig::builder()
        .broken_target(name("broken"), broken, Origin::Builtin("builtin:test"))
        .build();
    let enabled = EnabledOutputs::new(BTreeMap::from([(name("broken"), vec![0])]));
    let host = host(Platform::Linux);
    let layout = layout();
    let set = Planner::new(&fs, &host, &layout).targets(&config, &enabled);
    assert_eq!(set.entries.len(), 1);
    assert_eq!(set.entries[0].path, p(".broken"));

    let reserved: Vec<&Reserved> = set.reserved.iter().map(|(r, _)| r).collect();
    assert_eq!(reserved.len(), 3);
    let (_, state_key) = set
        .reserved
        .iter()
        .find(|(r, _)| matches!(r, Reserved::StateDir(_)))
        .unwrap();
    assert_eq!(Ok(state_key.clone()), fs.location_key(&p(STATE_DIR)));
}

// Enabled outputs.

#[test]
fn a_new_output_is_created_with_its_desired_content() {
    let fs = MemFs::new();
    let mut def = output("app", "~/.config/app.conf");
    def.permissions = Some(Located::new(Permissions::new(0o600).unwrap(), at()));
    let fixture = Fixture::new().enable(def, template("host={{ host.hostname }}\n"));
    let (plan, diags) = fixture.plan(&fs);
    assert!(diags.is_empty());
    let item = only(&plan);
    assert_eq!(item.output, name("app"));
    assert_eq!(item.target, p(".config/app.conf"));
    assert_eq!(item.action, Action::Create);
    assert_eq!(item.disposition, Disposition::Proceed);
    assert!(matches!(
        item.origin,
        ItemOrigin::Enabled {
            ownership: Ownership::Full,
            takeover: false,
            ..
        }
    ));
    let desired = item.desired.as_ref().unwrap();
    assert_eq!(desired.bytes(), b"host=box\n");
    let n = meta(b"host=box\n", Some(0o600));
    assert_eq!(desired.metadata(), &n);
    assert_eq!(item.record, put(n, n));
    assert_eq!(item.record_before, None);
    assert_eq!(
        item.observation.entry,
        EntryState::Missing { blocker: None }
    );
    assert_eq!(plan.total_desired_bytes(), 9);
    assert!(!plan.strict_blocked());
}

#[test]
fn the_permission_is_compared_only_on_linux_and_macos() {
    let fs = MemFs::new();
    let mut def = output("app", "~/.app");
    def.permissions = Some(Located::new(Permissions::new(0o600).unwrap(), at()));
    let mut fixture = Fixture::new().enable(def, verbatim(b"x"));
    fixture.host = host(Platform::Windows);
    let (plan, _) = fixture.plan(&fs);
    assert_eq!(only(&plan).desired.as_ref().unwrap().metadata().mode, None);
}

#[test]
fn an_unchanged_target_under_a_new_name_renames_the_record() {
    let fs = MemFs::new();
    fs.write_file(".config/app.conf", b"A");
    let fixture = Fixture::new()
        .enable(output("renamed", "~/.config/app.conf"), verbatim(b"A"))
        .record(record(&fs, "old-name", ".config/app.conf", b"A", b"A"));
    let (plan, _) = fixture.plan(&fs);
    let item = only(&plan);
    assert_eq!(item.action, Action::Unchanged);
    assert_eq!(item.disposition, Disposition::Proceed);
    assert_eq!(item.record, RecordChange::Rename);
    assert_eq!(
        item.record_before.as_ref().unwrap().output,
        name("old-name")
    );
}

#[test]
fn rows_4_and_5_on_real_files() {
    let fs = MemFs::new();
    fs.write_file(".a", b"A");
    fs.write_file(".b", b"B");
    let fixture = Fixture::new()
        .enable(output("a", "~/.a"), verbatim(b"E"))
        .enable(output("b", "~/.b"), verbatim(b"A"))
        .record(record(&fs, "a", ".a", b"A", b"A"))
        .record(record(&fs, "b", ".b", b"A", b"A"));
    let (plan, _) = fixture.plan(&fs);
    let [a, b] = plan.items() else {
        panic!("{:#?}", plan.items())
    };
    assert_eq!(a.action, Action::Update);
    assert_eq!(a.disposition, Disposition::Proceed);
    assert_eq!(
        b.disposition,
        Disposition::Retain(RetainReason::DriftConflict)
    );
    assert!(b.drift);
    assert_eq!(plan.drift_conflicts().count(), 1);
}

#[test]
fn a_replaced_parent_makes_the_record_unconfirmed() {
    let fs = MemFs::new();
    fs.write_file(".config/app.conf", b"B");
    let mut stale = record(&fs, "app", ".config/app.conf", b"B", b"B");
    stale.parent = PersistentId {
        volume: None,
        file: 424_242,
    };
    // Without the confirmation this is an unmanaged file: retained, even
    // though the record says it is unmodified.
    let fixture = Fixture::new()
        .enable(output("app", "~/.config/app.conf"), verbatim(b"E"))
        .record(stale.clone());
    let (plan, _) = fixture.plan(&fs);
    let item = only(&plan);
    assert_eq!(
        item.disposition,
        Disposition::Retain(RetainReason::Unmanaged(EntryKind::Regular))
    );
    assert_eq!(item.record, RecordChange::Keep);
    assert_eq!(item.record_before.as_ref(), Some(&stale));

    // A matching file is adopted and its record replaced.
    let fixture = Fixture::new()
        .enable(output("app", "~/.config/app.conf"), verbatim(b"B"))
        .record(stale.clone());
    let (plan, _) = fixture.plan(&fs);
    let item = only(&plan);
    assert_eq!(item.disposition, Disposition::Proceed);
    assert_eq!(item.record, put(meta(b"B", None), meta(b"B", None)));
    assert_eq!(item.record_before.as_ref(), Some(&stale));
}

#[test]
fn a_record_directly_in_home_is_confirmed_against_home() {
    let fs = MemFs::new();
    fs.write_file(".gitconfig", b"A");
    let fixture = Fixture::new()
        .enable(output("git", "~/.gitconfig"), verbatim(b"E"))
        .record(record(&fs, "git", ".gitconfig", b"A", b"A"));
    let (plan, _) = fixture.plan(&fs);
    assert_eq!(only(&plan).action, Action::Update);
    assert_eq!(only(&plan).disposition, Disposition::Proceed);
}

#[test]
fn unmanaged_targets_follow_takeover() {
    let fs = MemFs::new();
    fs.write_file(".file", b"other");
    fs.symlink(".link", "/elsewhere");
    fs.mkdir(".dir");
    fs.special(".fifo", OtherKind::Fifo);
    for takeover in [false, true] {
        let mut fixture = Fixture::new();
        for (out, target) in [
            ("file", "~/.file"),
            ("link", "~/.link"),
            ("dir", "~/.dir"),
            ("fifo", "~/.fifo"),
        ] {
            let mut def = output(out, target);
            def.takeover = Located::new(takeover, at());
            fixture = fixture.enable(def, verbatim(b"new"));
        }
        let (plan, _) = fixture.plan(&fs);
        let got: Vec<Disposition> = plan.items().iter().map(|i| i.disposition).collect();
        let retain = |kind| Disposition::Retain(RetainReason::Unmanaged(kind));
        let expected_regular = if takeover {
            Disposition::Takeover
        } else {
            retain(EntryKind::Regular)
        };
        let expected_link = if takeover {
            Disposition::Takeover
        } else {
            retain(EntryKind::Symlink)
        };
        // Sorted by target: .dir, .fifo, .file, .link.
        assert_eq!(
            got,
            vec![
                retain(EntryKind::Directory),
                retain(EntryKind::Other(OtherKind::Fifo)),
                expected_regular,
                expected_link,
            ],
            "takeover={takeover}"
        );
    }
}

#[test]
fn create_only_leaves_an_existing_target_and_creates_a_missing_one() {
    let fs = MemFs::new();
    fs.write_file(".exists", b"user content");
    let mut exists = output("exists", "~/.exists");
    exists.ownership = Located::new(Ownership::CreateOnly, at());
    let mut missing = output("missing", "~/.missing");
    missing.ownership = Located::new(Ownership::CreateOnly, at());
    let fixture = Fixture::new()
        .enable(exists, verbatim(b"seed"))
        .enable(missing, verbatim(b"seed"));
    let (plan, _) = fixture.plan(&fs);
    let [exists, missing] = plan.items() else {
        panic!()
    };
    assert_eq!(exists.action, Action::Unchanged);
    assert_eq!(exists.record, RecordChange::Keep);
    assert_eq!(exists.record_before, None);
    assert_eq!(missing.action, Action::Create);
}

#[test]
fn keep_current_keeps_regular_file_contents() {
    let fs = MemFs::new();
    fs.write_file(".a", b"current");
    let mut fixture = Fixture::new()
        .enable(output("a", "~/.a"), verbatim(b"new"))
        .enable(output("b", "~/.b"), verbatim(b"new"));
    let (plan, _) = fixture.plan(&fs);
    assert!(plan.items().iter().all(|i| i.current.is_none()));

    fixture.keep_current = true;
    let (plan, _) = fixture.plan(&fs);
    assert_eq!(plan.items()[0].current.as_deref(), Some(&b"current"[..]));
    assert_eq!(plan.items()[1].current, None);
}

#[test]
fn a_render_error_fails_the_plan() {
    let fs = MemFs::new();
    let fixture = Fixture::new()
        .enable(
            output("broken", "~/.broken"),
            LoadedSource::template_for_tests(Default::default(), Default::default()),
        )
        .enable(output("fine", "~/.fine"), verbatim(b"x"));
    fixture.fails_with(&fs, codes::TEMPLATE_RENDER);

    let limits = RenderLimits {
        max_output_bytes: 4,
        ..RenderLimits::default()
    };
    let fixture =
        Fixture::new().enable(output("big", "~/.big"), template_with("0123456789", limits));
    fixture.fails_with(&fs, codes::TEMPLATE_OUTPUT_TOO_LARGE);
}

// Cleanup.

#[test]
fn cleanup_follows_the_cleanup_table() {
    let fs = MemFs::new();
    fs.write_file(".unmodified", b"A");
    fs.write_file(".modified", b"B");
    fs.mkdir(".dir");
    fs.write_file(&format!("{STATE_DIR}/kept"), b"A");
    fs.mkdir("real");
    fs.write_file("real/app.conf", b"A");
    fs.symlink("linked", "real");
    fs.write_file(".x.rosamta-tmp.1", b"A");
    let fixture = Fixture::new()
        .declare(output("unmodified", "~/.unmodified"))
        .record(record(&fs, "unmodified", ".unmodified", b"A", b"A"))
        .record(record(&fs, "modified", ".modified", b"A", b"A"))
        .record(record(&fs, "gone", ".gone", b"A", b"A"))
        .record(record(&fs, "dir", ".dir", b"A", b"A"))
        .record(record(
            &fs,
            "state",
            &format!("{STATE_DIR}/kept"),
            b"A",
            b"A",
        ))
        .record(record(&fs, "linked", "linked/app.conf", b"A", b"A"))
        .record(record(&fs, "temp", ".x.rosamta-tmp.1", b"A", b"A"));
    let (plan, _) = fixture.plan(&fs);
    let got: Vec<(&str, Action, Disposition, RecordChange)> = plan
        .items()
        .iter()
        .map(|i| (i.target.as_str(), i.action, i.disposition, i.record))
        .collect();
    let retain = |why| Disposition::Retain(why);
    assert_eq!(
        got,
        vec![
            (
                ".dir",
                Action::Delete,
                retain(RetainReason::UnsupportedType(EntryKind::Directory)),
                RecordChange::Keep
            ),
            (
                ".gone",
                Action::Unchanged,
                Disposition::Proceed,
                RecordChange::Remove
            ),
            (
                ".local/state/rosamta/kept",
                Action::Delete,
                retain(RetainReason::Reserved),
                RecordChange::Keep
            ),
            (
                ".modified",
                Action::Delete,
                retain(RetainReason::Modified),
                RecordChange::Keep
            ),
            (
                ".unmodified",
                Action::Delete,
                Disposition::Proceed,
                RecordChange::Remove
            ),
            (
                ".x.rosamta-tmp.1",
                Action::Delete,
                retain(RetainReason::Reserved),
                RecordChange::Keep
            ),
            (
                "linked/app.conf",
                Action::Delete,
                retain(RetainReason::LocationUnconfirmed),
                RecordChange::Keep
            ),
        ]
    );
    assert!(plan.items().iter().all(|i| i.origin == ItemOrigin::Cleanup
        && i.desired.is_none()
        && i.record_before.is_some()));
    let modified = &plan.items()[3];
    assert!(modified.drift);
}

#[test]
fn delete_modified_deletes_a_modified_old_output() {
    let fs = MemFs::new();
    fs.write_file(".a", b"B");
    fs.write_file(".b", b"B");
    let fixture = Fixture::new()
        .record(record(&fs, "a", ".a", b"A", b"A"))
        .record(record(&fs, "b", ".b", b"A", b"A"))
        .delete_modified(path_selector(".a"));
    let (plan, _) = fixture.plan(&fs);
    assert_eq!(
        plan.items()[0].disposition,
        Disposition::Resolve(Choice::Delete)
    );
    assert_eq!(plan.items()[0].record, RecordChange::Remove);
    assert_eq!(
        plan.items()[1].disposition,
        Disposition::Retain(RetainReason::Modified)
    );

    let all = Fixture::new()
        .record(record(&fs, "a", ".a", b"A", b"A"))
        .record(record(&fs, "b", ".b", b"A", b"A"))
        .delete_modified(Selector::All);
    let (plan, diags) = all.plan(&fs);
    assert!(
        plan.items()
            .iter()
            .all(|i| i.disposition == Disposition::Resolve(Choice::Delete))
    );
    assert!(diags.is_empty());
}

// forget_pending (§5.13).

#[test]
fn forget_pending_retains_enabled_and_cleanup_items() {
    let fs = MemFs::new();
    fs.write_file(".enabled", b"A");
    fs.write_file(".disabled", b"A");
    let mut enabled = record(&fs, "enabled", ".enabled", b"A", b"A");
    enabled.forget_pending = true;
    let mut disabled = record(&fs, "disabled", ".disabled", b"A", b"A");
    disabled.forget_pending = true;
    let fixture = Fixture::new()
        .enable(output("enabled", "~/.enabled"), verbatim(b"E"))
        .declare(output("disabled", "~/.disabled"))
        .record(enabled)
        .record(disabled);
    let (plan, _) = fixture.plan(&fs);
    for item in plan.items() {
        assert_eq!(
            item.disposition,
            Disposition::Retain(RetainReason::ForgetPending),
            "{}",
            item.target
        );
        assert_eq!(item.record, RecordChange::Keep);
    }
    assert_eq!(plan.items()[0].origin, ItemOrigin::Cleanup);
}

// Choices.

fn drifted(fs: &MemFs) -> Fixture {
    fs.write_file(".a", b"B");
    fs.write_file(".b", b"B");
    Fixture::new()
        .enable(output("a", "~/.a"), verbatim(b"A"))
        .enable(output("b", "~/.b"), verbatim(b"A"))
        .record(record(fs, "a", ".a", b"A", b"A"))
        .record(record(fs, "b", ".b", b"A", b"A"))
}

#[test]
fn a_path_choice_wins_over_all() {
    let fs = MemFs::new();
    let fixture = drifted(&fs)
        .drift(Selector::All, DriftChoice::Accept)
        .drift(path_selector(".a"), DriftChoice::Overwrite);
    let (plan, diags) = fixture.plan(&fs);
    assert!(diags.is_empty());
    let [a, b] = plan.items() else { panic!() };
    assert_eq!(a.disposition, Disposition::Resolve(Choice::Overwrite));
    assert_eq!(a.record, put(meta(b"A", None), meta(b"A", None)));
    assert_eq!(b.disposition, Disposition::Resolve(Choice::Accept));
    assert_eq!(b.record, put(meta(b"B", None), meta(b"A", None)));
    assert_eq!(plan.drift_conflicts().count(), 0);
}

#[test]
fn strict_mode_applies_no_choice_and_blocks() {
    let fs = MemFs::new();
    let mut fixture = drifted(&fs).drift(Selector::All, DriftChoice::Overwrite);
    fixture.choices.strict = true;
    let (plan, _) = fixture.plan(&fs);
    assert!(
        plan.items()
            .iter()
            .all(|i| i.disposition == Disposition::Retain(RetainReason::DriftConflict))
    );
    assert!(plan.strict_blocked());
}

#[test]
fn a_path_that_names_no_item_is_an_error() {
    let fs = MemFs::new();
    let fixture = drifted(&fs).drift(path_selector(".typo"), DriftChoice::Overwrite);
    fixture.fails_with(&fs, codes::CHOICES_UNKNOWN_TARGET);
    let fixture = drifted(&fs).delete_modified(path_selector(".typo"));
    fixture.fails_with(&fs, codes::CHOICES_UNKNOWN_TARGET);
}

#[test]
fn a_choice_on_an_item_without_a_conflict_is_a_warning() {
    let fs = MemFs::new();
    fs.write_file(".clean", b"A");
    let fixture = drifted(&fs)
        .enable(output("clean", "~/.clean"), verbatim(b"A"))
        .record(record(&fs, "clean", ".clean", b"A", b"A"))
        .drift(path_selector(".clean"), DriftChoice::Overwrite)
        .delete_modified(path_selector(".a"));
    let (plan, diags) = fixture.plan(&fs);
    assert_eq!(
        warnings(&diags),
        vec![codes::CHOICES_NO_CONFLICT, codes::CHOICES_NO_CONFLICT]
    );
    assert!(!diags.has_errors());
    assert_eq!(plan.drift_conflicts().count(), 2);
}

#[test]
fn overwrite_and_accept_on_one_item_is_an_error() {
    let fs = MemFs::new();
    let fixture = drifted(&fs)
        .drift(path_selector(".a"), DriftChoice::Overwrite)
        .drift(path_selector(".a"), DriftChoice::Accept);
    fixture.fails_with(&fs, codes::APPLY_CHOICE_CONFLICT);

    // A path choice settles a conflict between `All` choices.
    let fixture = drifted(&fs)
        .drift(Selector::All, DriftChoice::Overwrite)
        .drift(Selector::All, DriftChoice::Accept)
        .drift(path_selector(".a"), DriftChoice::Accept);
    let diags = fixture.fails_with(&fs, codes::APPLY_CHOICE_CONFLICT);
    let conflicts = diags
        .iter()
        .filter(|d| d.code == codes::APPLY_CHOICE_CONFLICT)
        .count();
    assert_eq!(conflicts, 1, "only .b has both choices");
}

#[test]
fn a_path_selector_matches_by_location() {
    let fs = MemFs::new();
    fs.mkdir(".config");
    let fixture = {
        fs.write_file(".config/app.conf", b"B");
        Fixture::new()
            .enable(output("app", "~/.config/app.conf"), verbatim(b"A"))
            .record(record(&fs, "app", ".config/app.conf", b"A", b"A"))
            .drift(path_selector(".config/app.conf"), DriftChoice::Accept)
    };
    let (plan, _) = fixture.plan(&fs);
    assert_eq!(
        only(&plan).disposition,
        Disposition::Resolve(Choice::Accept)
    );
}

// Ordering and ancestors.

#[test]
fn cleanup_items_come_first_and_each_group_is_sorted() {
    let fs = MemFs::new();
    fs.write_file(".z-old", b"A");
    fs.write_file(".a-old", b"A");
    let fixture = Fixture::new()
        .enable(output("z", "~/.z"), verbatim(b"x"))
        .enable(output("a", "~/.a"), verbatim(b"x"))
        .record(record(&fs, "z-old", ".z-old", b"A", b"A"))
        .record(record(&fs, "a-old", ".a-old", b"A", b"A"));
    let (plan, _) = fixture.plan(&fs);
    let order: Vec<&str> = plan.items().iter().map(|i| i.target.as_str()).collect();
    assert_eq!(order, vec![".a-old", ".z-old", ".a", ".z"]);
}

#[test]
fn a_parent_deleted_in_this_batch_frees_the_new_target() {
    let fs = MemFs::new();
    fs.write_file(".config/app", b"A");
    let fixture = Fixture::new()
        .enable(output("new", "~/.config/app/conf"), verbatim(b"x"))
        .record(record(&fs, "old", ".config/app", b"A", b"A"));
    let (plan, _) = fixture.plan(&fs);
    let [old, new] = plan.items() else { panic!() };
    assert_eq!(old.action, Action::Delete);
    assert_eq!(new.observation.entry, EntryState::Missing { blocker: None });
    assert_eq!(
        new.observation.parents,
        vec![fs.file_id(".config").unwrap()]
    );
    assert_eq!(new.action, Action::Create);

    // A retained old output stays the blocker for check_plan to report.
    fs.write_file(".config/app", b"modified");
    let (plan, _) = fixture.plan(&fs);
    let new = &plan.items()[1];
    assert_eq!(
        new.observation.entry,
        EntryState::Missing {
            blocker: Some((p(".config/app"), EntryKind::Regular))
        }
    );
}

// The memory budget.

#[test]
fn rendered_content_counts_against_the_budget() {
    let fs = MemFs::new();
    let mut fixture = Fixture::new()
        .enable(output("a", "~/.a"), template("0123456789"))
        .enable(output("b", "~/.b"), template("0123456789"));
    fixture.budget = PlanBudget {
        max_total_bytes: 25,
        used_bytes: 0,
    };
    let (plan, _) = fixture.plan(&fs);
    assert_eq!(plan.total_desired_bytes(), 20);

    fixture.budget.used_bytes = 6;
    let diags = fixture.fails_with(&fs, codes::PLAN_BUDGET_EXCEEDED);
    let d = diags
        .iter()
        .find(|d| d.code == codes::PLAN_BUDGET_EXCEEDED)
        .unwrap();
    assert!(d.message.contains("26 bytes"), "{}", d.message);
}

#[test]
fn verbatim_content_is_not_counted_twice() {
    let fs = MemFs::new();
    let mut fixture = Fixture::new().enable(output("a", "~/.a"), verbatim(&[0; 20]));
    fixture.budget = PlanBudget {
        max_total_bytes: 25,
        used_bytes: 20,
    };
    let (plan, _) = fixture.plan(&fs);
    assert_eq!(plan.total_desired_bytes(), 20);
}

#[test]
fn kept_current_content_counts_against_the_budget() {
    let fs = MemFs::new();
    fs.write_file(".a", &[1; 30]);
    let mut fixture = Fixture::new().enable(output("a", "~/.a"), template("small"));
    fixture.keep_current = true;
    fixture.budget = PlanBudget {
        max_total_bytes: 32,
        used_bytes: 0,
    };
    let diags = fixture.fails_with(&fs, codes::PLAN_BUDGET_EXCEEDED);
    let d = diags
        .iter()
        .find(|d| d.code == codes::PLAN_BUDGET_EXCEEDED)
        .unwrap();
    assert!(d.message.contains("a (35 bytes)"), "{}", d.message);

    fixture.keep_current = false;
    fixture.plan(&fs);
}
