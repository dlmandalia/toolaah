// U0.8 visible tests. Full names are `types_clock::<name>` so the issue's
// `cargo nextest run --workspace -E 'test(/types_clock/)'` selects them once U0.9 adds the workspace.

mod types_clock {
    use std::fs;
    use std::path::{Path, PathBuf};
    use toolaah_types::*;

    fn g() -> UnitFactor {
        UnitFactor::new(10_000).unwrap()
    }

    fn kg() -> UnitFactor {
        UnitFactor::new(10_000_000).unwrap()
    }

    #[test]
    fn at_fr_39_a() {
        let half_kg_in_g = Qty::from_e4(5_000).convert(kg(), g()).unwrap();
        let total = Qty::from_e4(5_000_000).checked_add(half_kg_in_g).unwrap();
        assert_eq!(total, Qty::from_e4(10_000_000));

        assert_eq!(
            Qty::from_e4(10_005).convert(kg(), g()),
            Ok(Qty::from_e4(10_005_000))
        );
        assert_eq!(Qty::from_e4(1).convert(g(), kg()), Err(TypesError::Inexact));

        assert_eq!(
            Qty::from_e4(i64::MAX).convert(kg(), g()),
            Err(TypesError::Overflow)
        );
        assert_eq!(UnitFactor::new(0), Err(TypesError::InvalidFactor));
        assert_eq!(UnitFactor::new(-1), Err(TypesError::InvalidFactor));
        assert_eq!(
            Qty::from_e4(i64::MAX).checked_add(Qty::from_e4(1)),
            Err(TypesError::Overflow)
        );
        assert_eq!(
            Qty::from_e4(i64::MIN).checked_sub(Qty::from_e4(1)),
            Err(TypesError::Overflow)
        );
    }

    fn round(paise: i64) -> (i64, i64) {
        let r = Money::from_paise(paise).round_rupee().unwrap();
        (r.rounded.paise(), r.round_off.paise())
    }

    #[test]
    fn at_fr_45_a() {
        assert_eq!(round(1049), (1000, -49));
        assert_eq!(round(1050), (1100, 50));
        assert_eq!(round(1051), (1100, 49));
        assert_eq!(round(-1050), (-1100, -50));
        assert_eq!(round(-1049), (-1000, 49));
        assert_eq!(round(0), (0, 0));
        // i64::MAX ends in 07 paise and i64::MIN in -08, so both round toward
        // zero and stay in range: whole-rupee rounding cannot overflow i64.
        assert_eq!(round(i64::MAX), (i64::MAX - 7, -7));
        assert_eq!(round(i64::MIN), (i64::MIN + 8, 8));

        assert_eq!(
            Money::from_paise(i64::MAX).checked_add(Money::from_paise(1)),
            Err(TypesError::Overflow)
        );
        assert_eq!(
            Money::from_paise(i64::MIN).checked_sub(Money::from_paise(1)),
            Err(TypesError::Overflow)
        );
        assert_eq!(
            Money::from_paise(5).checked_sub(Money::from_paise(7)),
            Ok(Money::from_paise(-2))
        );
    }

    #[test]
    fn at_fr_77_a() {
        let ten_g = Qty::from_e4(10 * 10_000);
        let hundred_g = Qty::from_e4(100 * 10_000);
        let gold = value_at_rate(hundred_g, Money::from_paise(7_000_000), ten_g).unwrap();
        assert_eq!((gold.numer(), gold.denom()), (70_000_000, 1));
        assert_eq!(gold.round_rupee(), Ok(Money::from_paise(70_000_000)));

        // Silver: Rs 85000 per kg, 2.5 kg -> Rs 212500.
        let silver = exact(25_000, 8_500_000, 10_000);
        assert_eq!((silver.numer(), silver.denom()), (21_250_000, 1));

        assert_eq!(
            value_at_rate(hundred_g, Money::from_paise(7_000_000), Qty::from_e4(0)),
            Err(TypesError::InvalidFactor)
        );
        assert_eq!(
            value_at_rate(hundred_g, Money::from_paise(7_000_000), Qty::from_e4(-1)),
            Err(TypesError::InvalidFactor)
        );
        assert_eq!(
            value_at_rate(Qty::from_e4(i64::MAX), Money::from_paise(7_000_000), ten_g),
            Err(TypesError::Overflow)
        );
        // 1 g at 1 paisa per 10 g is 0.1 paise exactly, never Inexact (owner decision, FR-45).
        let tenth = value_at_rate(Qty::from_e4(10_000), Money::from_paise(1), ten_g).unwrap();
        assert_eq!((tenth.numer(), tenth.denom()), (1, 10));
        assert_eq!(tenth.round_rupee(), Ok(Money::from_paise(0)));
    }

    fn exact(qty_e4: i64, rate: i64, basis_e4: i64) -> ExactMoney {
        value_at_rate(
            Qty::from_e4(qty_e4),
            Money::from_paise(rate),
            Qty::from_e4(basis_e4),
        )
        .unwrap()
    }

    #[test]
    fn exact_money_rounds_once() {
        // Lowest terms with a positive denominator, so equal values compare equal.
        let a = exact(20_000, 1, 100_000);
        assert_eq!((a.numer(), a.denom()), (1, 5));
        assert_eq!(a, exact(10_000, 2, 100_000));
        let neg = exact(-10_000, 1, 30_000);
        assert_eq!((neg.numer(), neg.denom()), (-1, 3));

        // 1049.9 paise rounds to Rs 10; 1050 paise rounds up to Rs 11.
        assert_eq!(
            exact(10_499, 1, 10).round_rupee(),
            Ok(Money::from_paise(1000))
        );
        assert_eq!(exact(1050, 1, 1).round_rupee(), Ok(Money::from_paise(1100)));
        // 99.5 paise rounds to Rs 1: only the rupee step rounds, never the paise.
        assert_eq!(exact(995, 1, 10).round_rupee(), Ok(Money::from_paise(100)));
        // 1499/30 = 49.97 paise, just under half a rupee, stays at Rs 0.
        assert_eq!(exact(1499, 1, 30).round_rupee(), Ok(Money::from_paise(0)));
        // Exactly 50 paise as 150/3 rounds up; negatives half away from zero.
        assert_eq!(exact(150, 1, 3).round_rupee(), Ok(Money::from_paise(100)));
        assert_eq!(exact(-150, 1, 3).round_rupee(), Ok(Money::from_paise(-100)));
        assert_eq!(exact(-1499, 1, 30).round_rupee(), Ok(Money::from_paise(0)));
        assert_eq!(
            exact(-1050, 1, 1).round_rupee(),
            Ok(Money::from_paise(-1100))
        );

        // Largest representable whole paise still rounds; past i64 is Overflow.
        assert_eq!(
            exact(i64::MAX, 1, 1).round_rupee(),
            Ok(Money::from_paise(i64::MAX - 7))
        );
        assert_eq!(
            value_at_rate(
                Qty::from_e4(i64::MAX),
                Money::from_paise(2),
                Qty::from_e4(1)
            ),
            Err(TypesError::Overflow)
        );
    }

    #[test]
    fn ids_and_version() {
        assert_eq!(TradeId::new(5).get(), 5);
        assert_eq!(EventSeq::new(9).get(), 9);
        assert_eq!(OutboxId::new(-3).get(), -3);
        assert_eq!(Version::INITIAL, Version::new(1));
        assert_eq!(Version::INITIAL.get(), 1);
        assert_eq!(Version::INITIAL.next(), Ok(Version::new(2)));
        assert_eq!(Version::new(i32::MAX).next(), Err(TypesError::Overflow));
    }

    fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rs_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    fn has_word(text: &str, word: &str) -> bool {
        let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
        text.match_indices(word).any(|(i, _)| {
            let before = text[..i].chars().next_back().is_none_or(|c| !is_ident(c));
            let after = text[i + word.len()..]
                .chars()
                .next()
                .is_none_or(|c| !is_ident(c));
            before && after
        })
    }

    #[test]
    fn money_has_no_float() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        rs_files(&src, &mut files);
        assert!(!files.is_empty(), "no .rs files under {}", src.display());
        for file in files {
            let text = fs::read_to_string(&file).unwrap();
            for word in ["f32", "f64"] {
                assert!(!has_word(&text, word), "{word} in {}", file.display());
            }
        }
    }

    #[derive(Debug, PartialEq)]
    struct HotPath {
        name: String,
        crates: Vec<String>,
        contracts: String,
    }

    fn parse_hld_table(md: &str) -> Vec<HotPath> {
        let mut rows = Vec::new();
        let mut in_section = false;
        let mut in_table = false;
        for line in md.lines() {
            if line.starts_with("## ") {
                in_section = line.starts_with("## 1 ");
                continue;
            }
            if !in_section {
                continue;
            }
            if line.starts_with("|hot path|") {
                in_table = true;
                continue;
            }
            if !in_table {
                continue;
            }
            if !line.starts_with('|') {
                break;
            }
            if line.starts_with("|---") {
                continue;
            }
            let cols: Vec<&str> = line.trim_matches('|').split('|').collect();
            assert_eq!(cols.len(), 3, "row: {line}");
            let crates = cols[1]
                .split(|c: char| c.is_whitespace() || c == ',')
                .map(|t| t.trim_matches('`'))
                .filter(|t| t.starts_with("toolaah-"))
                .map(String::from)
                .collect();
            rows.push(HotPath {
                name: cols[0].to_string(),
                crates,
                contracts: cols[2].to_string(),
            });
        }
        rows
    }

    fn parse_basic_string(s: &str) -> (String, &str) {
        let body = s.strip_prefix('"').expect("string must start with a quote");
        let mut out = String::new();
        let mut chars = body.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => return (out, &body[i + 1..]),
                '\\' => match chars.next() {
                    Some((_, '"')) => out.push('"'),
                    Some((_, '\\')) => out.push('\\'),
                    other => panic!("unsupported escape {other:?}"),
                },
                _ => out.push(c),
            }
        }
        panic!("unterminated string: {s}");
    }

    enum Value {
        Str(String),
        Arr(Vec<String>),
    }

    fn parse_value(s: &str) -> Value {
        let s = s.trim();
        if let Some(mut rest) = s.strip_prefix('[') {
            let mut items = Vec::new();
            loop {
                rest = rest.trim_start();
                if let Some(tail) = rest.strip_prefix(']') {
                    assert!(tail.trim().is_empty(), "trailing text: {tail}");
                    return Value::Arr(items);
                }
                let (item, tail) = parse_basic_string(rest);
                items.push(item);
                rest = tail.trim_start();
                rest = rest.strip_prefix(',').unwrap_or(rest);
            }
        }
        let (text, tail) = parse_basic_string(s);
        assert!(tail.trim().is_empty(), "trailing text: {tail}");
        Value::Str(text)
    }

    type Partial = (Option<String>, Option<Vec<String>>, Option<String>);

    fn parse_hot_paths_toml(toml: &str) -> Vec<HotPath> {
        let mut entries = Vec::new();
        let mut current: Option<Partial> = None;
        let mut finish = |cur: Option<Partial>| {
            if let Some((name, crates, contracts)) = cur {
                entries.push(HotPath {
                    name: name.expect("missing name"),
                    crates: crates.expect("missing crates"),
                    contracts: contracts.expect("missing contracts"),
                });
            }
        };
        for line in toml.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "[[hot_path]]" {
                finish(current.take());
                current = Some((None, None, None));
                continue;
            }
            let entry = current.as_mut().expect("key outside [[hot_path]]");
            let (key, value) = line.split_once('=').expect("expected key = value");
            match (key.trim(), parse_value(value)) {
                ("name", Value::Str(v)) if entry.0.is_none() => entry.0 = Some(v),
                ("crates", Value::Arr(v)) if entry.1.is_none() => entry.1 = Some(v),
                ("contracts", Value::Str(v)) if entry.2.is_none() => entry.2 = Some(v),
                (k, _) => panic!("unexpected or duplicate key: {k}"),
            }
        }
        finish(current.take());
        entries
    }

    #[test]
    fn hot_paths_toml_lists_03_hld_test_1() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let md = fs::read_to_string(root.join("03-hld-test.md")).unwrap();
        let toml = fs::read_to_string(root.join("contracts/hot-paths.toml")).unwrap();

        let expected = parse_hld_table(&md);
        let names: Vec<&str> = expected.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "WA parser",
                "claim / idempotency",
                "allocator",
                "DO/PF numbers",
                "money / tax",
                "EOD recon",
                "ledger",
            ]
        );
        assert_eq!(
            expected[2].crates,
            ["toolaah-alloc-engine", "toolaah-alloc"]
        );
        assert_eq!(
            expected[4].crates,
            ["toolaah-types", "toolaah-pricing", "toolaah-tax"]
        );

        assert_eq!(parse_hot_paths_toml(&toml), expected);
    }
}
