//! Carries out plans for random trees on a disk in memory that behaves like a Mac's: it ignores case and
//! accent spelling, keeps empty folders, and refuses to overwrite.

use super::tests::{drive, tree};
use super::*;
use crate::core::drive::DriveFolder;
use crate::core::media::file_type;
use crate::core::names::folders;
use crate::core::steps::{order, Step};
use crate::core::tree::Scope;
use proptest::prelude::*;

const SCOPE: &str = "IN";
const CASES: u32 = 256;

#[derive(Debug, Clone, Default)]
struct Disk {
    files: BTreeMap<NameKey, (String, String)>,
    folders: BTreeMap<NameKey, String>,
}

impl Disk {
    /// The path as the disk would spell it: folders that exist keep their spelling.
    fn spelled(&self, path: &str) -> String {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        if folder.is_empty() {
            return name.to_string();
        }
        let folder = match self.folders.get(&NameKey::new(folder)) {
            Some(known) => known.clone(),
            None => self.spelled(folder),
        };
        format!("{folder}/{name}")
    }

    fn refusal(&self, path: &str) -> Option<String> {
        let key = NameKey::new(path);
        if self.files.contains_key(&key) || self.folders.contains_key(&key) {
            return Some(format!("{path} is taken"));
        }
        let file = folders(path).find(|f| self.files.contains_key(&NameKey::new(f)));
        file.map(|f| format!("{f} is a file, not a folder"))
    }

    fn put(&mut self, path: &str, file: &str) -> Result<(), String> {
        if let Some(refusal) = self.refusal(path) {
            return Err(refusal);
        }
        let path = self.spelled(path);
        for folder in folders(&path) {
            let key = NameKey::new(folder);
            self.folders.entry(key).or_insert(folder.to_string());
        }
        self.files
            .insert(NameKey::new(&path), (path, file.to_string()));
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str, file: &str) -> Result<(), String> {
        let key = NameKey::new(from);
        match self.files.get(&key) {
            Some((path, there)) if path == from && there == file => {}
            other => return Err(format!("{file} is not at {from}, but {other:?}")),
        }
        if key != NameKey::new(to) {
            if let Some(refusal) = self.refusal(to) {
                return Err(refusal);
            }
        }
        self.files.remove(&key);
        self.put(to, file)
    }
}

type Disks = BTreeMap<u8, Disk>;

fn number(id: &DriveId) -> u8 {
    id.as_str()[34..].parse().unwrap()
}

fn read(disks: &Disks) -> Tree {
    let rows: Vec<(u8, &str, &str)> = disks
        .iter()
        .flat_map(|(n, d)| d.files.values().map(|(p, f)| (*n, p.as_str(), f.as_str())))
        .collect();
    tree(&rows)
}

fn run(disks: &mut Disks, step: &Step) -> Result<(), String> {
    match step {
        Step::Park(m) | Step::Rename(m) => {
            if matches!(step, Step::Park(_)) {
                assert_eq!(m.from.folder(), m.to.folder());
                assert_eq!(file_type(m.from.name()), file_type(m.to.name()));
            }
            let disk = disks.get_mut(&number(&m.drive)).ok_or("no such drive")?;
            disk.rename(m.from.as_str(), m.to.as_str(), m.file.id.as_str())
        }
        Step::Copy(c) => {
            for source in c.sources.iter() {
                let disk = &disks[&number(&source.drive)];
                let there = disk.files.get(&NameKey::new(source.path.as_str()));
                if there.map(|(_, f)| f.as_str()) != Some(c.file.id.as_str()) {
                    return Err(format!("{:?} is not at {source}", c.file.id));
                }
            }
            let disk = disks.get_mut(&number(&c.to.drive)).ok_or("no such drive")?;
            disk.put(c.to.path.as_str(), c.file.id.as_str())
        }
    }
}

fn scope() -> Scope {
    let folder = DriveFolder::new(SCOPE).unwrap();
    Scope::new([2, 3].map(|n| (drive(n), folder.clone())))
}

fn plan_for(disks: &Disks, wanted: &Wanted) -> Plan {
    compare(&read(disks), wanted, &BTreeSet::new())
}

type Spot = (DriveId, (NameKey, String), String);

fn spot(item: &Item) -> Spot {
    let Place { drive, path } = &item.place;
    (drive.clone(), place_key(path), item.file.id.to_string())
}

fn spots(items: impl IntoIterator<Item = Item>) -> BTreeSet<Spot> {
    items.into_iter().map(|i| spot(&i)).collect()
}

fn outside(disks: &Disks) -> Vec<Item> {
    let scope = scope();
    let items = read(disks);
    let kept = items.items().filter(|i| !scope.contains(&i.place));
    kept.collect()
}

fn identities(disks: &Disks) -> BTreeSet<FileId> {
    read(disks).items().map(|i| i.file.id).collect()
}

fn a_path() -> impl Strategy<Value = String> {
    let folder = prop::sample::select(vec!["", "D/", "d/", "E/", "E/F/", "A.MOV/", "\u{e9}/"]);
    let name = prop::sample::select(vec![
        "A.MOV",
        "a.mov",
        "B.MOV",
        "C.WAV",
        "\u{e9}.mov",
        "e\u{301}.mov",
        "E",
        "secondsticks-parked-1-A.MOV",
    ]);
    (folder, name).prop_map(|(folder, name)| format!("{folder}{name}"))
}

/// On which drive, whether in the scope, the path, and which file.
type Put = (u8, bool, String, u8);

fn puts(most: usize) -> impl Strategy<Value = Vec<Put>> {
    let put = (1u8..=3, prop::bool::weighted(0.8), a_path(), 0u8..8);
    prop::collection::vec(put, 0..most)
}

fn place(put: &Put) -> String {
    let (_, inside, path, _) = put;
    let top = if *inside { SCOPE } else { "OUT" };
    format!("{top}/{path}")
}

/// Drive 1 has every file and is only a source. What a disk refuses is left out.
fn disks(puts: &[Put]) -> Disks {
    let mut disks: Disks = (1..=3).map(|n| (n, Disk::default())).collect();
    for f in 0..8 {
        let disk = disks.get_mut(&1).unwrap();
        disk.put(&format!("CARD/{f}.MOV"), &f.to_string()).unwrap();
    }
    for put in puts {
        let disk = disks.get_mut(&put.0).unwrap();
        let _refused = disk.put(&place(put), &put.3.to_string());
    }
    disks
}

/// The files in the scope of `now` moved to other places there, and `more`. The first `dropped` on each
/// drive are not wanted, so they are leftovers unless wanted elsewhere on it. File
/// number `nested` goes into a folder that takes the name of a file. Shuffling the places of
/// what is there makes many chains and circles.
fn reorganised(now: &Disks, dropped: usize, shift: usize, nested: usize, more: &[Put]) -> Wanted {
    let mut wanted: Disks = [(2, Disk::default()), (3, Disk::default())].into();
    let now = read(now);
    let scope = scope();
    for (n, disk) in &mut wanted {
        let here: Vec<Item> = now
            .items()
            .filter(|i| i.place.drive == drive(*n) && scope.contains(&i.place))
            .skip(dropped)
            .collect();
        for (i, item) in here.iter().enumerate() {
            let to = &here[(i + shift) % here.len()].place.path;
            let to = match i == nested {
                true => format!("{to}/N.MOV"),
                false => to.to_string(),
            };
            disk.put(&to, item.file.id.as_str()).unwrap();
        }
    }
    for put in more.iter().filter(|p| p.0 != 1 && p.1) {
        let disk = wanted.get_mut(&put.0).unwrap();
        let _refused = disk.put(&place(put), &put.3.to_string());
    }
    Wanted::new(read(&wanted), scope).unwrap()
}

/// Any wanted tree at all, possible or not.
fn arbitrary(puts: &[Put]) -> Wanted {
    let mut rows = BTreeMap::new();
    for put in puts.iter().filter(|p| p.0 != 1 && p.1) {
        rows.insert((put.0, place(put)), put.3.to_string());
    }
    let rows: Vec<_> = rows
        .iter()
        .map(|((n, p), f)| (*n, p.as_str(), f.as_str()))
        .collect();
    Wanted::new(tree(&rows), scope()).unwrap()
}

fn finishes(start: &Disks, wanted: &Wanted) -> Result<(), TestCaseError> {
    let plan = plan_for(start, wanted);
    if !plan.conflicts.is_empty() {
        prop_assert!(order(&plan).is_err());
        return Ok(());
    }
    let untouched = outside(start);
    let files = identities(start);
    let mut expected = spots(wanted.tree().items());
    expected.extend(spots(plan.leftovers.iter().cloned()));
    expected.extend(spots(untouched.iter().cloned()));

    let steps = order(&plan).unwrap();
    let mut disks = start.clone();
    for stopped_after in 0..=steps.len() {
        if let Some(step) = stopped_after.checked_sub(1).map(|i| &steps[i]) {
            let done = run(&mut disks, step);
            prop_assert!(done.is_ok(), "{done:?} at {step:?} of {steps:#?}");
        }
        prop_assert_eq!(&outside(&disks), &untouched);
        prop_assert_eq!(&identities(&disks), &files);

        let again = plan_for(&disks, wanted);
        prop_assert!(again.conflicts.is_empty(), "{:?}", again.conflicts);
        let mut resumed = disks.clone();
        for step in order(&again).unwrap() {
            let done = run(&mut resumed, &step);
            prop_assert!(done.is_ok(), "{done:?} at {step:?}");
            prop_assert_eq!(&identities(&resumed), &files);
            prop_assert_eq!(&outside(&resumed), &untouched);
        }
        prop_assert_eq!(&spots(read(&resumed).items()), &expected);
        let end = plan_for(&resumed, wanted);
        prop_assert!(end.renames.is_empty() && end.copies.is_empty());
        prop_assert_eq!(end.leftovers.len(), plan.leftovers.len());
    }
    prop_assert_eq!(&spots(read(&disks).items()), &expected);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: CASES, failure_persistence: None, ..Default::default() })]

    #[test]
    fn reorganising_reaches_the_wanted_tree_from_any_step(
        now in puts(14), dropped in 0usize..3, shift in 0usize..5,
        nested in 0usize..9, more in puts(5)
    ) {
        let start = disks(&now);
        finishes(&start, &reorganised(&start, dropped, shift, nested, &more))?;
    }

    #[test]
    fn any_wanted_tree_is_reached_or_refused(now in puts(5), want in puts(8)) {
        finishes(&disks(&now), &arbitrary(&want))?;
    }

    #[test]
    fn input_order_does_not_matter(
        (rows, shuffled) in puts(14).prop_flat_map(|p| {
            let rows: Vec<Item> = read(&disks(&p)).items().collect();
            (Just(rows.clone()), Just(rows).prop_shuffle())
        }),
        want in puts(8)
    ) {
        let build = |rows: &[Item]| {
            Tree::new(rows.iter().map(|i| {
                let Place { drive, path } = i.place.clone();
                let file = i.file.id.clone();
                (crate::core::location::Location { file, drive, path }, i.file.size)
            }))
            .unwrap()
        };
        let wanted = arbitrary(&want);
        let backwards: Vec<Item> = {
            let mut items: Vec<Item> = wanted.tree().items().collect();
            items.reverse();
            items
        };
        let plan = compare(&build(&rows), &wanted, &BTreeSet::new());
        let other = Wanted::new(build(&backwards), scope()).unwrap();
        let again = compare(&build(&shuffled), &other, &BTreeSet::new());
        prop_assert_eq!(&plan, &again);
        prop_assert_eq!(order(&plan).ok(), order(&again).ok());
    }
}

#[test]
fn the_random_trees_are_worth_testing() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let strategy = (puts(14), 0usize..3, 0usize..5, 0usize..9, puts(5));
    let (mut ordered, mut parked, mut copied, mut kept) = (0, 0, 0, 0);
    for _ in 0..500 {
        let (now, dropped, shift, nested, more) = strategy.new_tree(&mut runner).unwrap().current();
        let start = disks(&now);
        let plan = plan_for(&start, &reorganised(&start, dropped, shift, nested, &more));
        let Ok(steps) = order(&plan) else { continue };
        ordered += 1;
        parked += i32::from(steps.iter().any(|s| matches!(s, Step::Park(_))));
        copied += i32::from(steps.iter().any(|s| matches!(s, Step::Copy(_))));
        kept += i32::from(!plan.leftovers.is_empty());
    }
    let seen =
        format!("{ordered} ordered, {parked} parked, {copied} copied, {kept} with leftovers");
    assert!(
        ordered > 250 && parked > 50 && copied > 100 && kept > 100,
        "{seen}"
    );
    println!("{seen}");
}
