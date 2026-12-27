use super::*;
use crate::core::drive::DriveFolder;
use crate::core::location::Location;
use crate::core::steps::{check, order, DriveFacts, Problem, Step};
use crate::core::tree::Scope;

const SOURCE: u8 = 1;
const TARGET: u8 = 2;

pub(super) fn drive(n: u8) -> DriveId {
    DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap()
}

fn path(p: &str) -> DrivePath {
    DrivePath::new(p).unwrap()
}

fn id(f: &str) -> FileId {
    FileId::new(f).unwrap()
}

/// Drive, path and file. Every file is as many bytes as its name is long.
type Row<'a> = (u8, &'a str, &'a str);

pub(super) fn tree(rows: &[Row]) -> Tree {
    Tree::new(rows.iter().map(|(d, p, f)| {
        let location = Location {
            file: id(f),
            drive: drive(*d),
            path: path(p),
        };
        (location, f.len() as u64)
    }))
    .unwrap()
}

fn scope(folders: &[&str]) -> Scope {
    Scope::new(
        folders
            .iter()
            .map(|f| (drive(TARGET), DriveFolder::new(f).unwrap())),
    )
}

/// The wanted rows are paths and files on the target.
fn planned_in(folders: &[&str], current: &[Row], want: &[(&str, &str)]) -> Plan {
    planned_doubting(folders, current, want, &[])
}

fn planned(current: &[Row], want: &[(&str, &str)]) -> Plan {
    planned_in(&[""], current, want)
}

fn planned_doubting(
    folders: &[&str],
    current: &[Row],
    want: &[(&str, &str)],
    disagreeing: &[&str],
) -> Plan {
    let rows: Vec<Row> = want.iter().map(|(p, f)| (TARGET, *p, *f)).collect();
    let wanted = Wanted::new(tree(&rows), scope(folders)).unwrap();
    let disagreeing = disagreeing.iter().map(|f| id(f)).collect();
    compare(&tree(current), &wanted, &disagreeing)
}

fn renames(plan: &Plan) -> Vec<(&str, &str, Change)> {
    let rows = plan.renames.iter();
    rows.map(|r| (r.from.path.as_str(), r.to.as_str(), r.change))
        .collect()
}

fn at(items: &[Item]) -> Vec<&str> {
    items.iter().map(|i| i.place.path.as_str()).collect()
}

fn steps(plan: &Plan) -> Vec<String> {
    let steps = order(plan).unwrap();
    steps
        .iter()
        .map(|s| match s {
            Step::Park(m) => format!("park {} > {}", m.from, m.to),
            Step::Rename(m) => format!("rename {} > {}", m.from, m.to),
            Step::Copy(c) => format!("copy {}", c.to.path),
        })
        .collect()
}

fn item(d: u8, p: &str, f: &str) -> Item {
    tree(&[(d, p, f)]).items().next().unwrap()
}

#[test]
fn files_are_matched_by_identity_not_name() {
    let current = [(TARGET, "A.MOV", "a"), (TARGET, "B.MOV", "b")];
    let plan = planned(&current, &[("A.MOV", "a"), ("D/C.MOV", "b")]);
    assert_eq!(at(&plan.in_place), ["A.MOV"]);
    assert_eq!(renames(&plan), [("B.MOV", "D/C.MOV", Change::Filename)]);
    assert!(plan.copies.is_empty() && plan.leftovers.is_empty() && plan.conflicts.is_empty());
}

#[test]
fn a_rename_says_whether_the_filename_changes() {
    let current = [
        (TARGET, "X/A.MOV", "a"),
        (TARGET, "X/B.MOV", "b"),
        (TARGET, "X/C.MOV", "c"),
    ];
    let want = [("Y/A.MOV", "a"), ("X/b.mov", "b"), ("X/D.MOV", "c")];
    assert_eq!(
        renames(&planned(&current, &want)),
        [
            ("X/A.MOV", "Y/A.MOV", Change::FolderOnly),
            ("X/B.MOV", "X/b.mov", Change::FilenameCase),
            ("X/C.MOV", "X/D.MOV", Change::Filename),
        ]
    );
}

#[test]
fn accent_spelling_and_folder_case_are_never_renamed() {
    let current = [(TARGET, "DI\u{301}A/cafe\u{301}.mov", "a")];
    let plan = planned_in(&["D\u{ed}A"], &current, &[("D\u{ed}a/caf\u{e9}.mov", "a")]);
    assert_eq!(plan.in_place, [item(TARGET, current[0].1, "a")]);
    assert!(plan.renames.is_empty() && plan.leftovers.is_empty());
}

#[test]
fn places_pair_by_filename_then_folder_then_order() {
    let current = [
        (TARGET, "1/A.MOV", "a"),
        (TARGET, "2/B.MOV", "a"),
        (TARGET, "3/C.MOV", "a"),
    ];
    let want = [("0/Z.MOV", "a"), ("3/D.MOV", "a"), ("4/B.MOV", "a")];
    assert_eq!(
        renames(&planned(&current, &want)),
        [
            ("1/A.MOV", "0/Z.MOV", Change::Filename),
            ("2/B.MOV", "4/B.MOV", Change::FolderOnly),
            ("3/C.MOV", "3/D.MOV", Change::Filename),
        ]
    );
}

#[test]
fn places_beyond_those_there_are_copied_from_anywhere_after_the_renames() {
    let current = [(SOURCE, "S/A.MOV", "a"), (TARGET, "OLD/A.MOV", "a")];
    let plan = planned(&current, &[("NEW/A.MOV", "a"), ("NEW/B.MOV", "a")]);
    assert_eq!(
        renames(&plan),
        [("OLD/A.MOV", "NEW/A.MOV", Change::FolderOnly)]
    );
    let sources = [
        item(SOURCE, "S/A.MOV", "a").place,
        item(TARGET, "NEW/A.MOV", "a").place,
    ];
    assert_eq!(plan.copies.len(), 1);
    assert_eq!(plan.copies[0].to.path.as_str(), "NEW/B.MOV");
    assert_eq!(plan.copies[0].sources[..], sources);
}

#[test]
fn one_missing_place_among_thousands_with_the_same_contents_is_found() {
    const PLACES: usize = 5_000;
    let name = |top: &str, n: usize| format!("{top}/CARD {}/CLIP{n:04}.XML", n % 50);
    let (source, old, new) = (
        (0..PLACES).map(|n| name("S", n)).collect::<Vec<_>>(),
        (0..PLACES).map(|n| name("OLD", n)).collect::<Vec<_>>(),
        (0..PLACES).map(|n| name("NEW", n)).collect::<Vec<_>>(),
    );
    let there = |n: usize| match n {
        7 => None,
        _ if n % 2 == 0 => Some(&new[n]),
        _ => Some(&old[n]),
    };
    let mut current: Vec<Row> = source
        .iter()
        .map(|p| (SOURCE, p.as_str(), "same"))
        .collect();
    let on_target = (0..PLACES).filter_map(there);
    current.extend(on_target.map(|p| (TARGET, p.as_str(), "same")));
    let want: Vec<(&str, &str)> = new.iter().map(|p| (p.as_str(), "same")).collect();

    let started = std::time::Instant::now();
    let plan = planned(&current, &want);
    let steps = order(&plan).unwrap();
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    assert_eq!(plan.in_place.len(), PLACES / 2);
    assert_eq!(plan.renames.len(), PLACES / 2 - 1);
    assert_eq!(steps.len(), PLACES / 2);
    let missing: Vec<_> = plan.copies.iter().map(|c| c.to.path.as_str()).collect();
    assert_eq!(missing, [new[7].as_str()]);

    let none_there: Vec<Row> = current.iter().copied().filter(|r| r.0 == SOURCE).collect();
    let started = std::time::Instant::now();
    assert_eq!(planned(&none_there, &want).copies.len(), PLACES);
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
}

#[test]
fn spare_and_unwanted_places_are_leftovers() {
    let current = [
        (SOURCE, "A.MOV", "a"),
        (TARGET, "A.MOV", "a"),
        (TARGET, "B.MOV", "a"),
        (TARGET, "C.MOV", "c"),
    ];
    let plan = planned(&current, &[("A.MOV", "a")]);
    assert_eq!(at(&plan.leftovers), ["B.MOV", "C.MOV"]);
}

#[test]
fn files_outside_the_scope_stay_and_are_mentioned_if_copied() {
    let current = [
        (TARGET, "OTHER/A.MOV", "a"),
        (TARGET, "OTHER/B.MOV", "b"),
        (TARGET, "BACKUP 2/C.MOV", "c"),
    ];
    let plan = planned_in(&["BACKUP"], &current, &[("BACKUP/A.MOV", "a")]);
    assert_eq!(at(&plan.outside), ["OTHER/A.MOV"]);
    assert_eq!(plan.copies.len(), 1);
    assert!(plan.renames.is_empty() && plan.leftovers.is_empty());
}

#[test]
fn a_wanted_place_outside_the_scope_is_refused() {
    let wanted = Wanted::new(tree(&[(TARGET, "X/A.MOV", "a")]), scope(&["Y"]));
    assert!(wanted.unwrap_err().to_string().contains("outside"));
}

#[test]
fn a_tree_refuses_contradictions() {
    let location = |f: &str| Location {
        file: id(f),
        drive: drive(1),
        path: path("A"),
    };
    assert!(Tree::new([(location("a"), 1), (location("a"), 1)]).is_ok());
    assert!(Tree::new([(location("a"), 1), (location("a"), 2)]).is_err());
    assert!(Tree::new([(location("a"), 1), (location("b"), 1)]).is_err());
}

#[test]
fn a_path_held_by_a_file_that_stays_is_a_conflict() {
    let current = [(SOURCE, "a", "a"), (TARGET, "d", "z")];
    for want in ["D", "D/A.MOV"] {
        let plan = planned(&current, &[(want, "a")]);
        let expected = Conflict::Held {
            wanted: item(TARGET, want, "a"),
            by: item(TARGET, "d", "z"),
        };
        assert_eq!(plan.conflicts, [expected]);
        assert_eq!(at(&plan.leftovers), ["d"]);
        assert!(order(&plan).is_err());
    }
}

#[test]
fn a_folder_at_the_wanted_path_is_a_conflict_even_if_it_empties() {
    let current = [(TARGET, "D/A.MOV", "a")];
    let plan = planned(&current, &[("D", "a")]);
    let expected = Conflict::FolderThere {
        wanted: item(TARGET, "D", "a"),
        inside: item(TARGET, "D/A.MOV", "a"),
    };
    assert_eq!(plan.conflicts, [expected]);
}

#[test]
fn wanted_files_that_cannot_share_a_disk_are_conflicts() {
    let current = [(SOURCE, "1", "a"), (SOURCE, "2", "b")];
    for (first, second) in [
        ("D/A.MOV", "d/a.mov"),
        ("cafe\u{301}", "caf\u{e9}"),
        ("D", "D/A.MOV"),
    ] {
        let plan = planned(&current, &[(first, "a"), (second, "b")]);
        let expected = Conflict::WantedClash {
            first: item(TARGET, first, "a"),
            second: item(TARGET, second, "b"),
        };
        assert_eq!(plan.conflicts, [expected]);
    }
}

#[test]
fn one_file_wanted_under_two_accent_spellings_is_wanted_once() {
    let current = [(SOURCE, "1", "a")];
    let plan = planned(&current, &[("cafe\u{301}", "a"), ("caf\u{e9}", "a")]);
    assert_eq!(plan.copies.len(), 1);
    assert!(plan.conflicts.is_empty());
}

#[test]
fn a_drive_that_tells_more_names_apart_is_a_conflict() {
    for (first, second) in [("A", "a"), ("D/A", "d/B"), ("D", "D/A")] {
        let current = [(TARGET, first, "a"), (TARGET, second, "b")];
        let plan = planned(&current, &[]);
        assert!(
            matches!(plan.conflicts[..], [Conflict::CurrentClash { .. }]),
            "{first} {second}"
        );
        let elsewhere = [(SOURCE, first, "a"), (SOURCE, second, "b")];
        assert!(planned(&elsewhere, &[]).conflicts.is_empty());
    }
}

#[test]
fn a_file_that_is_nowhere_is_a_conflict() {
    let plan = planned(&[], &[("A", "a")]);
    let wanted = item(TARGET, "A", "a");
    assert_eq!(plan.conflicts, [Conflict::NoSource { wanted }]);
}

#[test]
fn a_file_whose_hashes_disagree_is_neither_copied_nor_accepted() {
    let current = [
        (SOURCE, "A", "a"),
        (TARGET, "A", "a"),
        (TARGET, "B", "b"),
        (TARGET, "OLD", "b"),
    ];
    let want = [("A", "a"), ("C", "a")];
    let plan = planned_doubting(&[""], &current, &want, &["a", "b"]);
    let expected = Conflict::HashesDisagree {
        file: item(TARGET, "A", "a").file,
        wanted: ["A", "C"].map(|p| item(TARGET, p, "a").place).into(),
        existing: [SOURCE, TARGET].map(|d| item(d, "A", "a").place).into(),
    };
    assert_eq!(plan.conflicts, [expected]);
    assert!(plan.in_place.is_empty() && plan.copies.is_empty() && plan.renames.is_empty());
    assert_eq!(at(&plan.leftovers), ["B", "OLD"]);
}

#[test]
fn chains_run_from_the_free_end_and_copies_come_last() {
    let current = [
        (SOURCE, "N", "n"),
        (TARGET, "A", "a"),
        (TARGET, "B", "b"),
        (TARGET, "C", "c"),
    ];
    let plan = planned(&current, &[("A", "n"), ("B", "a"), ("C", "b"), ("D", "c")]);
    assert_eq!(
        steps(&plan),
        ["rename C > D", "rename B > C", "rename A > B", "copy A"]
    );
}

#[test]
fn a_swap_parks_one_file_where_scan_still_sees_it() {
    use crate::core::media::{file_type, FileType, Kind};
    let current = [(TARGET, "D/A.MOV", "a"), (TARGET, "D/B.MOV", "b")];
    let plan = planned(&current, &[("D/A.MOV", "b"), ("D/B.MOV", "a")]);
    assert_eq!(
        steps(&plan),
        [
            "park D/A.MOV > D/secondsticks-parked-1-A.MOV",
            "rename D/B.MOV > D/A.MOV",
            "rename D/secondsticks-parked-1-A.MOV > D/B.MOV",
        ]
    );
    assert_eq!(
        file_type("secondsticks-parked-1-A.MOV"),
        FileType::Known(Kind::Video)
    );
}

#[test]
fn stopping_after_parking_does_not_swap_a_leftover_for_the_parked_file() {
    let want = [("X/A.MOV", "b"), ("Y/A.MOV", "a")];
    let current = [
        (TARGET, "X/A.MOV", "a"),
        (TARGET, "Y/A.MOV", "b"),
        (TARGET, "Z/a.mov", "a"),
    ];
    let plan = planned(&current, &want);
    assert_eq!(at(&plan.leftovers), ["Z/a.mov"]);
    let parked = "X/secondsticks-parked-1-A.MOV";
    assert!(steps(&plan)[0].ends_with(parked));
    let stopped = [(TARGET, parked, "a"), current[1], current[2]];
    assert_eq!(at(&planned(&stopped, &want).leftovers), ["Z/a.mov"]);
}

#[test]
fn a_temporary_name_is_never_one_in_use() {
    let taken = "SECONDSTICKS-parked-1-a.mov";
    let current = [
        (TARGET, "A.MOV", "a"),
        (TARGET, "B.MOV", "b"),
        (TARGET, taken, "c"),
    ];
    let plan = planned(&current, &[("A.MOV", "b"), ("B.MOV", "a"), (taken, "c")]);
    assert_eq!(steps(&plan)[0], "park A.MOV > secondsticks-parked-2-A.MOV");
}

#[test]
fn a_file_can_move_into_a_folder_that_takes_its_own_name() {
    let plan = planned(&[(TARGET, "A", "a")], &[("A/A", "a")]);
    let expected = [
        "park A > secondsticks-parked-1-A",
        "rename secondsticks-parked-1-A > A/A",
    ];
    assert_eq!(steps(&plan), expected);
}

#[test]
fn a_case_only_rename_is_one_step() {
    let plan = planned(&[(TARGET, "a.mov", "a")], &[("A.MOV", "a")]);
    assert_eq!(steps(&plan), ["rename a.mov > A.MOV"]);
}

fn facts(free: u64, reserve: u64, files: &[&str], folders: &[&str]) -> DriveFacts {
    DriveFacts {
        drive: drive(TARGET),
        free,
        reserve,
        other_files: files.iter().map(|f| path(f)).collect(),
        folders: folders
            .iter()
            .map(|f| DriveFolder::new(f).unwrap())
            .collect(),
    }
}

#[test]
fn the_check_needs_room_for_copies_and_the_reserve() {
    let current = [(SOURCE, "A", "12345"), (TARGET, "B", "b")];
    let steps = order(&planned(&current, &[("A", "12345"), ("C", "b")])).unwrap();
    assert!(check(&steps, &[facts(15, 10, &[], &[])]).is_empty());
    let problem = Problem::NoSpace {
        drive: drive(TARGET),
        needed: 5,
        free: 14,
        reserve: 10,
    };
    assert_eq!(check(&steps, &[facts(14, 10, &[], &[])]), [problem]);

    let only_renames = order(&planned(&current[1..], &[("C", "b")])).unwrap();
    assert!(check(&only_renames, &[facts(0, 10, &[], &[])]).is_empty());
    let unknown = Problem::NoFacts {
        drive: drive(TARGET),
    };
    assert_eq!(check(&only_renames, &[]), [unknown]);
}

#[test]
fn the_check_finds_names_the_tree_does_not_have() {
    let steps = order(&planned(&[(SOURCE, "A", "a")], &[("D/caf\u{e9}", "a")])).unwrap();
    let to = || item(TARGET, "D/caf\u{e9}", "a").place;
    let held = |by: &str| Problem::Held {
        to: to(),
        by: path(by),
    };
    for file in ["d/CAFE\u{301}", "d"] {
        assert_eq!(check(&steps, &[facts(9, 0, &[file], &[])]), [held(file)]);
    }
    let folder = DriveFolder::new("D/CAF\u{c9}").unwrap();
    assert_eq!(
        check(&steps, &[facts(9, 0, &["D/x"], &["D", folder.as_str()])]),
        [Problem::FolderThere { to: to(), folder }]
    );
}

#[test]
fn totals_count_places_and_bytes() {
    let current = [
        (SOURCE, "N", "new"),
        (TARGET, "A", "a"),
        (TARGET, "B", "bb"),
        (TARGET, "C", "c"),
        (TARGET, "Z", "zzzz"),
    ];
    let want = [
        ("A", "a"),
        ("D/B", "bb"),
        ("E", "c"),
        ("N", "new"),
        ("M", "new"),
    ];
    let of = |files, bytes| Total { files, bytes };
    let expected = Totals {
        in_place: of(1, 1),
        renames: [(Change::FolderOnly, of(1, 2)), (Change::Filename, of(1, 1))].into(),
        copies: of(2, 6),
        leftovers: of(1, 4),
    };
    assert_eq!(totals(&planned(&current, &want)), expected);
}
