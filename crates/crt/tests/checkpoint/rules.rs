//! The option `--rules` and the saves of the walking scripts under the newest
//! rules. Other tests pin those scripts to an earlier release, so this file
//! is where they still meet every new rule.

use super::*;

/// What a new campaign writes as its rules, and its world as its wave.
fn saved_waves(crt: &Sandbox, name: &str) -> (Value, Value) {
    let file: Value = serde_json::from_slice(&fs::read(crt.dir.join(name)).unwrap()).unwrap();
    (
        file["game"]["campaign_rules"]["wave"].clone(),
        file["game"]["state"]["world"]["wave"].clone(),
    )
}

/// `--rules` starts a campaign with the wave of that release. Load the save
/// without the option and check that it keeps the wave, and that a campaign
/// without the option still gets the newest one.
#[test]
fn a_campaign_keeps_the_rules_of_the_release_it_named() {
    let crt = Sandbox::new("");
    let release = pinned::PINNED_RELEASE;
    let older = json!(crt_core::Wave::of_release(release).unwrap());
    let newest = json!(crt_core::Wave::CURRENT);
    assert_ne!(older, newest);
    let start = ["--campaign", "--replay", ".", "--save", SAVE];
    crt.replay(&[&["--rules", release][..], &start].concat());
    assert_eq!(saved_waves(&crt, SAVE), (older.clone(), older.clone()));
    crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(saved_waves(&crt, SAVE), (older.clone(), older));
    crt.replay(&start);
    assert_eq!(saved_waves(&crt, SAVE), (newest.clone(), newest));
}

/// Every use of the option that cannot start a campaign with the named rules
/// is refused with its reason in the language of the player.
#[test]
fn unusable_rules_are_refused_in_both_languages() {
    let crt = Sandbox::new("");
    let release = pinned::PINNED_RELEASE;
    let cases: [(&[&str], &str, &str); 9] = [
        (
            &["--campaign", "--rules", "0.206.0"],
            "규칙을 알 수 없는 릴리스",
            "no rules are known for release 0.206.0",
        ),
        (
            &["--campaign", "--rules", "9.9.9"],
            "규칙을 알 수 없는 릴리스",
            "no rules are known for release 9.9.9",
        ),
        (
            &["--campaign", "--rules"],
            "릴리스 번호가 필요",
            "--rules requires a release",
        ),
        (
            &["--campaign", "--rules", "--replay"],
            "릴리스 번호가 필요",
            "--rules requires a release",
        ),
        (
            &["--campaign", "--rules", release, "--rules", release],
            "한 번만",
            "--rules can only be used once",
        ),
        (
            &["--load", SAVE, "--rules", release],
            "저장 파일은 시작할 때의 규칙",
            "a saved game keeps its rules",
        ),
        (
            &["--import-bn", "a.sav", "--rules", release],
            "BN에서 가져온 캠페인",
            "a BN import plays by the newest rules",
        ),
        (
            &["--import-bn-world", "a.sav", "--rules", release],
            "BN에서 가져온 캠페인",
            "a BN import plays by the newest rules",
        ),
        (
            &["--survival", "--rules", release],
            "새 --campaign에만",
            "--rules requires a new --campaign",
        ),
    ];
    for (args, ko, en) in cases {
        for (language, expected) in [("ko", ko), ("en", en)] {
            let args = [&["--lang", language][..], args].concat();
            let out = crt.run(&args);
            let error = String::from_utf8_lossy(&out.stderr);
            assert!(!out.status.success(), "{args:?}");
            assert!(error.contains(expected), "{args:?}: {error}");
        }
    }
}

/// The parts of two final states that differ. A whole state is too long to
/// read in the report of a failure.
fn differing<'a>(one: &'a Value, other: &'a Value) -> Vec<&'a str> {
    let keys = |value: &'a Value| value.as_object().unwrap().keys();
    let mut names: Vec<&str> = keys(one)
        .chain(keys(other))
        .filter(|key| one.get(*key) != other.get(*key))
        .map(String::as_str)
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The final state of a run, or why the client refused one of its keys. The
/// place of that key depends on where the replay began, so it is left out.
fn outcome(crt: &Sandbox, args: &[&str]) -> Result<Value, String> {
    let out = crt.run(args);
    if out.status.success() {
        return Ok(serde_json::from_slice(&out.stdout).unwrap());
    }
    let error = String::from_utf8_lossy(&out.stderr);
    match error.split_once("Caused by:") {
        Some((_, cause)) => Err(cause.trim().to_owned()),
        None => panic!("{args:?}: {error}"),
    }
}

/// Play combat, vehicle, homestead, trade, sense and tactics scripts with
/// the newest rules. Save in the middle, load in another process and go on.
/// The result must be that of the run without a save. No game value is fixed.
/// A new fight rule can leave the survivor where a later key has no use. Both
/// runs must then refuse it for the same reason, and at least eleven scripts
/// must still play to their end.
#[test]
fn walking_scripts_resume_alike_under_the_newest_rules() {
    let script = include_str!("../../data/road-trip.keys");
    let trip = script.lines().collect::<String>();
    let outbound = trip.strip_suffix('.').unwrap();
    let strong = [
        "--campaign",
        "--seed",
        "4",
        "--strength",
        "20",
        "--dexterity",
        "20",
        "--melee",
        "10",
    ];
    // Residents fight at the shelter doorway, delaying the bicycle and garden
    // walks and moving away from the player at the end of the errand.
    let bike = "aeddvawssssssssssssssss1aaa$x3.$i1/horn_bi";
    let garden = "aeddvawsssssssssssssssss|6t.|6s*2.|6";
    // The burden of the bag lowers dodge, so four blows break the grab at the door.
    let bank = "\"a....22222ssss3666988888888777887788";
    let errand = "2233333333333333333333333333333332233322222222144478888\"";
    let cases: [(&[&str], &str, &str); 14] = [
        (&["--campaign"], "aeddva g>>>>", ">>>>"),
        (&["--campaign"], "aeddva g>>>>>>>>d;2.", "ad"),
        (&["--campaign", "--seed", "42"], "aeddvag>>", "@v1"),
        (
            &[
                "--campaign",
                "--melee",
                "5",
                "--shelter-item",
                "manual_boxing",
            ],
            "w@m.@s2.@t2",
            "._c",
        ),
        (&["--campaign"], bike, "cycle.."),
        (&strong, outbound, ".5s5$e$b$t1."),
        (
            &["--campaign", "--skill", "fabrication:2"],
            "aeddva|1b/constr_ch",
            "air..",
        ),
        (
            &["--campaign", "--start-day", "18", "--season-days", "14"],
            garden,
            "4f",
        ),
        (
            &[
                "--campaign",
                "--seed",
                "24",
                "--shelter-item",
                "pur_tablets",
            ],
            "aeddvawsssssssssssss..s;58!.|4f",
            ".;58",
        ),
        (&["--campaign"], "ws\"s1", ".\"b4."),
        (&["--campaign", "--skill", "survival:2"], bank, errand),
        (&["--campaign"], "ws\"f.y[\"", "]\"t.\"d1."),
        (&["--campaign", "--start-hour", "0"], "^&~", "1^"),
        (&["--campaign"], "aeddva g>>>>>>>>d^&", "a"),
    ];
    let crt = Sandbox::new("");
    let mut finished = 0;
    for (start, first, rest) in cases {
        let whole = format!("{first}{rest}");
        let through = outcome(&crt, &[start, &["--replay", &whole]].concat());
        let _ = fs::remove_file(crt.dir.join(SAVE));
        let half = outcome(
            &crt,
            &[start, &["--replay", first, "--save", SAVE]].concat(),
        );
        let resumed = match half {
            Ok(_) => outcome(&crt, &["--load", SAVE, "--replay", rest]),
            Err(cause) => Err(cause),
        };
        match (resumed, through) {
            (Ok(resumed), Ok(through)) => {
                assert_eq!(differing(&resumed, &through), [""; 0], "{start:?} {whole}");
                finished += 1;
            }
            (resumed, through) => assert_eq!(
                resumed.map(|_| "no refusal"),
                through.map(|_| "no refusal"),
                "{start:?} {whole}"
            ),
        }
    }
    assert!(finished >= 11, "only {finished} scripts play to their end");
}
