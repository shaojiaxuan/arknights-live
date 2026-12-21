//! SH_REAL_FIXES (2026-12-15): opt-in fixes where the remake (upstream dev 8772b8fc, and so our port) departs from the
//! game's own data / description, found by a check of the remake's leader kits against the game data (2026-12-15; all of them
//! are on in training). Not upstream ports (that is
//! SH_DEV_FIXES): each one is our reading of the official text or blackboard, documented at its call site.
//! The value is `all` or a comma list of the short names below; unset or empty = every fix off, i.e. the engine bit for bit
//! as before. An unknown name panics, so a typo cannot silently leave a fix off.

/// short names, in bit order
const NAMES: &[&str] = &["storm", "chaindecay", "chargereset", "beast", "shellzone", "summonexcl", "childexcl", "poolextra", "bossclock", "orchestra", "bossstep", "hitround", "buffround", "speedfloor", "zerostats", "fixedstep", "stalkertaunt", "encounters", "statusimmune", "skillclock", "bossack", "fpdamage", "fpinterval", "fpmove", "childslot"];

/// `storm`: hidden 假想敌：鳍's 雷暴天气 ("周期性雷击站位密集的我方单位", Weather.interval 30) strikes the densest 3×3 of our
/// units (Weather.atk_scale arts + Weather.ep_damage_ratio neural on each), not only a tile two units share — sim/content/regbosses.rs
pub const STORM: u32 = 1 << 0;
/// `chaindecay`: hidden 鳍's chain loses Charge.attack@chain.atk_scale (×0.75) per further jump, arts and neural ("每次跳跃伤害降低",
/// "每次传导都会衰减伤害"), as every other enemy chain of the remake — sim/content/regbosses.rs
pub const CHAINDECAY: u32 = 1 << 1;
/// `chargereset`: hidden 鳍's Charge stacks count consecutive attacks on one target only ("连续攻击同一目标时…"): a new target
/// starts again at 1 — sim/content/regbosses.rs
pub const CHARGERESET: u32 = 1 << 2;
/// `beast`: 矩兽's 【非命】 adds Overload.block_volume to its block weight ("自身占用阻挡数…提升": 最终攻势 2 → 3) instead of setting
/// it; 【明力】's damage cut applies to physical and arts damage only ("受到的物理与法术伤害大幅降低"), not true — sim/content/regbosses.rs
pub const BEAST: u32 = 1 << 3;
/// `shellzone`: 刺胄之弹's blast leaves its 3×3 zone for killed.duration s; every second (from the blast) each unit inside takes
/// killed.value physical and a killed.stun stun (PRTS 爆炸模式), instead of one stun + DoT on the units there at the blast —
/// sim/content/bosses.rs
pub const SHELLZONE: u32 = 1 << 4;
/// `summonexcl`: under SH_ENEMY_BUFFS a leader's mid-fight summons (刺胄之弹, 胄's drones, 余音) take the real buffs with their own
/// key's enemy_exclude (补给线 / 攻坚装备XXXVII / LIX's HP spare the shell and 余音), as the wave spawns do — teach.rs, bosses.rs
pub const SUMMONEXCL: u32 = 1 << 5;
/// `childexcl` (2026-12-18): under SH_ENEMY_BUFFS an enemy spawned by another (器物 children, splits: helpers.js
/// spawnChildren with the parent's mods) takes the real buffs with its own key's enemy_exclude, as the wave spawns do (teach.rs
/// real_override), instead of the parent's HP / ATK multipliers. 补给线 VI and others spare the 器物 children: the replay of 18 real
/// rounds with such parents leaked 35–40 against 14 real, 12–17 with each child's own exclusions — sim/content/ekits.rs
pub const CHILDEXCL: u32 = 1 << 6;
/// `poolextra` (2026-12-18): a leader's pool at the fight's start is floor(single × (100 n + 1) / 100) for n seats
/// alive (35 of 35 real fights, n = 1, 3, 4), one single pool's 1 % above the remake's single (solo) or n × single (co-op) —
/// teach.rs run_final / boss_candidate_opts, coop.rs
pub const POOLEXTRA: u32 = 1 << 7;
/// the real start pool for `single` (one seat's pool) and n seats with SH_REAL_FIXES=poolextra, else None
pub fn pool_extra(single: f64, n: usize) -> Option<f64> { if on(POOLEXTRA) && single.is_finite() && single > 0.0 { Some((single * (100.0 * n as f64 + 1.0) / 100.0).floor()) } else { None } }

/// `bossclock` (2026-12-18): the solo leader fight (teach.rs run_final, the teacher's eval_boss) runs its countdown /
/// overtime clock at BOSS_CLOCK_SCALE (1.5) game seconds per real second instead of bossRules.timeScale (the remake's assumed 2×).
/// Live captures (leader rounds: 10 steps per wall second, the overtime drain 1 LP per 10 steps from step
/// ~1205) show ≈ 1.5 game s per real s: 艾雅法拉 S3 (15 s) ≈ 95–100 steps where the remake runs it 435–470 ticks, and
/// 243 normal rounds' Rust battle length ÷ live wall length has median 1.57 (IQR 1.48–1.64).
/// Empirical solo calibration. Use all,-bossclock to keep the configured countdown.
pub const BOSSCLOCK: u32 = 1 << 8;
/// game seconds per real second of the leader fight under `bossclock`
pub const BOSS_CLOCK_SCALE: f64 = 1.5;
/// `orchestra`: 残党 / 巫王乐团圆号手 and 鼓手 (enemy_1373_ltnhor / enemy_1376_ltndru and their _2, 特训敌人·致命 pool) get the kits
/// the remake leaves out (hasKit false): every third attack is the skill (spCost 2, SP from attacks) — the horn's strikes one
/// more ally within 1.5 of its target (「攻击2次后，下一次攻击额外攻击一个目标」, PRTS 劈音), the drummer's is an ATK ×1 arts blast
/// on every ally within 2.0 (PRTS 重奏), and the drummer attacks within 1.5 when unblocked (PRTS; its client range is
/// undefined, read as 0); not while silenced — sim/content/ekits.rs horn / drummer / real_has_kit, gated in enemies.rs on_spawn
pub const ORCHESTRA: u32 = 1 << 9;
/// Non-tutorial leader fields in the training engine take 20 simulation steps per game second.
pub const BOSSSTEP: u32 = 1 << 10;
/// Convert each damage event to single precision and round up before charging the leader pool.
pub const HITROUND: u32 = 1 << 11;
/// SH_ENEMY_BUFFS writes integer HP and attack back after each applicable multiplier.
pub const BUFFROUND: u32 = 1 << 12;
/// Default floor for moving enemies. Explicit overrides and stationary units keep their values.
pub const SPEEDFLOOR: u32 = 1 << 13;
/// Preserve explicit zero stats when the export normalized them to defaults.
pub const ZEROSTATS: u32 = 1 << 14;
/// Represent the field time step in whole units of 2^-32 seconds.
pub const FIXEDSTEP: u32 = 1 << 15;
/// Stalker base stats already include the reduced targeting priority.
pub const STALKERTAUNT: u32 = 1 << 16;
/// Bounty encounters with explicit skill data but no registered kit.
pub const ENCOUNTERS: u32 = 1 << 17;
/// Honor immunity names exported with the enemy definition.
pub const STATUSIMMUNE: u32 = 1 << 18;
/// Resolve enemy cooldown boundaries at Q32.32 precision.
pub const SKILLCLOCK: u32 = 1 << 19;

/// Group offline solo hits at each step. External confirmation uses explicit sequence numbers.
pub const BOSSACK: u32 = 1 << 20;
/// Q32.32 damage reduction and float32 minimum damage constant.
pub const FPDAMAGE: u32 = 1 << 21;
/// Q32.32 attack interval.
pub const FPINTERVAL: u32 = 1 << 22;
/// Q32.32 route distance and position updates.
pub const FPMOVE: u32 = 1 << 23;
/// Keep the runtime token flag when a child enters the helper field.
pub const CHILDSLOT: u32 = 1 << 24;

fn mask() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| parse(&std::env::var("SH_REAL_FIXES").unwrap_or_default()))
}

/// the mask of an SH_REAL_FIXES value (comma-separated, evaluated left to right)
fn parse(v: &str) -> u32 {
    let mut m = 0u32;
    for name in v.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()) {
        if name == "all" { m |= (1u32 << NAMES.len()) - 1; continue; }
        // "-name" takes a fix back out (e.g. all,-poolextra: a control run, 2026-12-18)
        if let Some(n) = name.strip_prefix('-') { match NAMES.iter().position(|x| *x == n) { Some(i) => { m &= !(1 << i); continue; } None => panic!("SH_REAL_FIXES: unknown fix {:?}", n) } }
        match NAMES.iter().position(|n| *n == name) {
            Some(i) => m |= 1 << i,
            None => panic!("SH_REAL_FIXES: unknown fix {:?} (known: all, {})", name, NAMES.join(", ")),
        }
    }
    m
}

/// is the fix `bit` (STORM, …) on
#[inline]
pub fn on(bit: u32) -> bool { mask() & bit != 0 }

/// SH_REAL_TRACE=<file> (verification only): the call sites of these fixes append one JSON line per event (both with the fix on
/// and off), tagged with the battle's seed / round / kind. Recording only reads the battle: games are the same with or without it.
fn trace_file() -> &'static Option<std::sync::Mutex<std::fs::File>> {
    static F: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        let p = std::env::var("SH_REAL_TRACE").ok().filter(|s| !s.is_empty())?;
        Some(std::sync::Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&p).unwrap_or_else(|e| panic!("SH_REAL_TRACE {}: {}", p, e))))
    })
}
#[inline]
pub fn trace_on() -> bool { trace_file().is_some() }
/// append `v` with the battle's seed, round, kind and time
pub fn trace(b: &crate::sim::Battle, mut v: serde_json::Value) {
    use std::io::Write;
    let f = match trace_file() { Some(f) => f, None => return };
    if let Some(o) = v.as_object_mut() {
        o.insert("seed".into(), b.seed.into()); o.insert("r".into(), b.round.into()); o.insert("kind".into(), b.kind.clone().into());
        o.insert("t".into(), serde_json::json!((b.time * 1000.0).round() / 1000.0));
    }
    if let Ok(mut f) = f.lock() { let _ = writeln!(f, "{}", v); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_includes_training_fixes_with_individual_opt_out() {
        let all = parse("all");
        assert_eq!(all, STORM | CHAINDECAY | CHARGERESET | BEAST | SHELLZONE | SUMMONEXCL | CHILDEXCL | POOLEXTRA | BOSSCLOCK | ORCHESTRA | BOSSSTEP | HITROUND | BUFFROUND | SPEEDFLOOR | ZEROSTATS | FIXEDSTEP | STALKERTAUNT | ENCOUNTERS | STATUSIMMUNE | SKILLCLOCK | BOSSACK | FPDAMAGE | FPINTERVAL | FPMOVE | CHILDSLOT);
        assert_eq!(parse("all,-bossclock"), all & !BOSSCLOCK);
        assert_eq!(parse("all,-bossclock,bossclock"), all);
        assert_eq!(parse("bossclock"), BOSSCLOCK);
        assert_eq!(parse(""), 0);
        assert_eq!(parse("all,-poolextra"), all & !POOLEXTRA);
        assert_eq!(parse("all,-childexcl"), all & !CHILDEXCL);
        assert_eq!(parse("all,-orchestra,-bossclock,-bossstep,-hitround,-buffround,-speedfloor,-zerostats,-fixedstep,-stalkertaunt,-encounters,-statusimmune,-skillclock,-bossack,-fpdamage,-fpinterval,-fpmove,-childslot"), (1 << 8) - 1);
    }
}
