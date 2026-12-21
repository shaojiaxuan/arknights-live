//! Ordered processing of the training effect schedule, shared by waves and summons.
use serde_json::Value;

pub(crate) fn excludes(buff: &Value, key: &str) -> bool {
    !key.is_empty()
        && buff
            .get("bbStr")
            .and_then(|s| s.get("enemy_exclude"))
            .and_then(Value::as_str)
            .is_some_and(|s| s.split('|').any(|k| k.trim() == key))
}

fn visit(effects: &Value, ids: &[String], key: &str, mut apply: impl FnMut(f64, f64)) {
    for id in ids {
        let rec = effects
            .get(id.as_str())
            .unwrap_or_else(|| panic!("SH_ENEMY_BUFFS: unknown effect {}", id));
        for buff in rec
            .get("buffs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let k = buff.get("key").and_then(Value::as_str).unwrap_or("");
            assert!(
                k == "enemy_attribute_mul",
                "SH_ENEMY_BUFFS: {} has an unsupported buff {}",
                id,
                k
            );
            if excludes(buff, key) {
                continue;
            }
            let factor = |name: &str| {
                buff.get("bb")
                    .and_then(|bb| bb.get(name))
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0)
            };
            apply(factor("max_hp"), factor("atk"));
        }
    }
}

pub(crate) fn product(effects: &Value, ids: &[String], key: &str) -> (f64, f64) {
    let mut mul = (1.0, 1.0);
    visit(effects, ids, key, |h, a| {
        mul.0 *= h;
        mul.1 *= a;
    });
    mul
}

/// Quantize the result of each multiplication at the integer attribute boundary.
/// The input spec may independently override one stat (e.g. a boss pool or a split's HP).
/// Only replay a stat if its supplied factor is the product for this enemy and this round.
pub(super) fn write_back(
    effects: &Value,
    ids: &[String],
    key: &str,
    base: (f64, f64),
    supplied: (f64, f64),
) -> (f64, f64) {
    let mut mul = (1.0, 1.0);
    let mut stat = base;
    let rounded = |n: f64| (n as f32).round_ties_even() as f64;
    visit(effects, ids, key, |h, a| {
        mul.0 *= h;
        mul.1 *= a;
        if h != 1.0 {
            stat.0 = rounded(stat.0 * h).max(1.0);
        }
        if a != 1.0 {
            stat.1 = rounded(stat.1 * a).max(0.0);
        }
    });
    if supplied.0 != mul.0 {
        stat.0 = base.0 * supplied.0;
    }
    if supplied.1 != mul.1 {
        stat.1 = base.1 * supplied.1;
    }
    stat
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_write_rounds_to_even_and_preserves_the_other_override() {
        let effects = json!({
            "x": {"buffs": [{"key":"enemy_attribute_mul","bb":{"max_hp":1.25,"atk":1.5}}]},
            "y": {"buffs": [{"key":"enemy_attribute_mul","bb":{"max_hp":2.0,"atk":1.5},
                             "bbStr":{"enemy_exclude":"other| child "}}]}
        });
        let list = ["x".to_owned(), "y".to_owned()];
        assert_eq!(product(&effects, &list, "child"), (1.25, 1.5));
        assert_eq!(
            write_back(&effects, &list, "child", (2.0, 3.0), (1.25, 1.5)),
            (2.0, 4.0)
        );
        assert_eq!(
            write_back(&effects, &list, "parent", (2.0, 3.0), (2.5, 2.25)),
            (4.0, 6.0)
        );
        assert_eq!(
            write_back(&effects, &list, "parent", (2.0, 3.0), (3.5, 2.25)),
            (7.0, 6.0)
        );
        assert_eq!(
            write_back(&effects, &list, "parent", (2.0, 3.0), (2.5, 0.5)),
            (4.0, 1.5)
        );
        assert_eq!(
            write_back(&effects, &[], "parent", (2.0, 3.0), (1.5, 0.5)),
            (3.0, 1.5)
        );
    }
}
