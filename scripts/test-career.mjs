// Run with Node 24, or Node 22 with --experimental-strip-types.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { examples } from '../ui/studio/career/demo.ts';
import { withOfficial, localMatch, localHighlights, layerValue, matchesQuery, rate, roundsOf, damageText, roundDamage, shopGroups, roundSpans, blankReason, resolveSklandStrategy } from '../ui/studio/career/model.ts';

assert.equal(examples.length, 20);
assert.ok(examples.every(m => !m.file && m.demo.length && m.id.startsWith('sample-')));
assert.equal(examples.filter(m => m.mode === '单人').length, 7);
assert.equal(rate(examples).text, '84.2%');
assert.deepEqual(examples.find(m => m.max === 7).demo.map(r => r.number), [1, 2, 3, 4, 5, 7]);
assert.equal(damageText(0), '0');
assert.equal(damageText(null), '—');

const rec = {file: 'example.jsonl', name: 'example'};
const row = localMatch(rec, {modeId: 'mode_single_19', finalHp: 4, cleared: false, openingBand: '复奏', strategy: '华法琳'});
assert.equal(row.strategy, '复奏');
assert.equal(row.result, 'unknown');
assert(matchesQuery(row, 'EXAMPLE.jsonl'));
assert(matchesQuery(row, '复奏'));
assert(matchesQuery({...row, units:[{name:'华法琳'}]}, '华法琳'));
assert(matchesQuery({...row, bonds:[{name:'精准'}]}, '精准'));
assert(!matchesQuery(row, '不存在'));
assert.equal(rate([row]).value, null);
assert.equal(localMatch(rec, {finalHp: 0}).result, 'loss');
assert.equal(localMatch(rec, {finalHp: 10, bossDefeatedTeam: true}).result, 'loss');
{
  const sf = localMatch(rec, {finalHp: 10, cleared: true, secretFailed: true, maxRound: 15});
  assert.equal(sf.result, 'win');
  assert.equal(sf.secretFailed, true);
  const sfZeroHp = localMatch(rec, {finalHp: 0, cleared: true, secretFailed: true, maxRound: 15});
  assert.equal(sfZeroHp.result, 'win');
  assert.equal(sfZeroHp.secretFailed, true);
}
assert.equal(localMatch(rec).unavailable, true);

const [round] = roundsOf({
  meta: {modeId: 'mode_single_19'},
  rounds: [{
    round: 15, battleStartMs: 23, startMs: 0, preBattleState: {phase:'battle', board: [], bench: []},
    summary: {activeBonds: [{id: 'test', name: '测试', stackCount: 81}], peakBonds: [{id: 'test',name:'测试', stackCount: 92}]},
    changes: {decisions: [], newElites: [], newEquips: []},
  }],
});
assert.equal(round.bonds[0].stack, 81);
assert.equal(round.ms, 0);
assert.equal(layerValue(round,'测试',false),81);
assert.equal(layerValue(round,'测试',true),92);
assert.equal(layerValue({...round,state:{phase:'prep'}},'测试',false),null);
console.log('PASS career preview isolation, incomplete matches, missing rounds, start vs peak and replay time');


const round8 = {
  round: 8, isBoss: false, preBattleState: { board: [], bench: [] },
  summary: { activeBonds: [], hpStart: 16, hpEnd: 16, hpLoss: 5, settledHp: 11, leaks: 5 },
  changes: { decisions: [], newElites: [], newEquips: [] },
};
const solo = { meta: {modeId: 'mode_single_19', mySeat: 1}, rounds: [round8] };
assert.deepEqual([roundsOf(solo)[0].hp, roundsOf(solo)[0].hpLoss], [11,5]);
const coop = { ...solo, meta: {modeId: 'mode_multi_normal', mySeat: 1} };
{
  // 人人漏怪时没有协防阶段，漏怪直接扣血；进入过协防却没有明细才留空。
  const r=roundsOf(coop)[0];
  assert.deepEqual([r.leaks,r.cover,r.saved,r.through],[5,0,0,5]);
  const lost=roundsOf({...coop,rounds:[{...round8,summary:{...round8.summary,assistMissing:true}}]})[0];
  assert.deepEqual([lost.leaks,lost.cover],[undefined,undefined]);
}
const quiet = (extra) => roundsOf({...coop, rounds:[{...round8, summary:{...round8.summary, leaks:0, ...extra}}]})[0];
assert.deepEqual([quiet().leaks, quiet().cover], [0,0], '无人漏怪时没有协防阶段');
assert.equal(quiet({assistMissing:true}).cover, undefined);
round8.summary.assist = {status: 'settled', pending:0, players:[{seat:1, leaks:5, caught:3, finalLeaks:2, timeoutLeaks:0}], defenders:[{seat:2,caught:3}]};
const assisted = roundsOf(coop)[0];
assert.deepEqual([assisted.leaks, assisted.cover, assisted.saved, assisted.through], [5,0,3,2]);
{
  const player={seat:1, leaks:5, caught:3, finalLeaks:1, timeoutLeaks:1};
  const r=roundsOf({...coop,rounds:[{...round8,summary:{...round8.summary,assist:{...round8.summary.assist,status:'timeout',players:[player]}}}]})[0];
  assert.deepEqual([r.leaks,r.cover,r.saved,r.through],[5,0,3,2],'超时没清掉的怪算最终漏怪');
}
round8.summary.assist.status = 'partial';
assert.equal(roundsOf(coop)[0].cover, undefined);
assert.deepEqual(shopGroups({actions:['sell','buy','pick','buy'].map(kind => ({kind,product:{chess:62}}))})
  .map(g => [g.kind,g.count]), [['buy',2],['pick',1],['sell',1]]);

const boss = {number: 15, state: {board:[{c:115},{c:115},{c:101}]}, board:[{},{},{}]};
const dmg = {
  round:15, partial:false, startedAt:100, endedAt:10700, dpsSeconds:2,
  players:[{seat:1,source:'reported',damage:210}],
  operators:[{seat:1,chess:115,damage:200},{seat:2,chess:115,damage:400},{seat:1,chess:null,damage:10}],
};
const analyze = () => roundDamage({...solo,damage:[dmg]},boss);
assert.equal(analyze().units[0].combined,2);
assert.equal(analyze().units[0].dps,100);
for (const dpsSeconds of [undefined, null, 0, -1, NaN, Infinity]) {
  const report=roundDamage({...solo, damage:[{...dmg,dpsSeconds}]},boss);
  assert.equal(report.units[0].dps,undefined,'计时缺失或无效时不回退到现实时间');
  assert.equal(report.units[0].damage,200);
}
{
  const speedKill = { ...dmg, dpsSeconds:4.55, operators:[{seat:1,chess:115,damage:24700000}] };
  assert.equal(roundDamage({...coop,damage:[speedKill]},boss).units[0].dps,5428571);
}
assert.equal(analyze().units.reduce((sum,u)=>sum+(u.damage??0),0),200);
assert.equal(analyze().extra[0].damage,10);
{
  // 0.2.7 起同名干员按实体编号各有一条记录：逐只对应，不再合计，也不掉进「另计伤害」。
  const twins={number:15,state:{board:[{id:7,c:115},{id:9,c:115},{id:4,c:101}]},board:[{name:'a'},{name:'b'},{name:'c'}]};
  const split={...dmg,operators:[{seat:1,chess:115,unitId:9,damage:200},{seat:1,chess:115,unitId:7,damage:150},{seat:1,chess:101,unitId:null,damage:30}]};
  const got=roundDamage({...solo,damage:[split]},twins);
  assert.deepEqual(got.units.map(u=>[u.name,u.damage,u.combined,u.included]),
    [['b',200,undefined,undefined],['a',150,undefined,undefined],['c',30,undefined,undefined]]);
  assert.equal(got.extra.length,0);
  // 只有一只造成过伤害时，另一只留空，不标「已合计」。
  const one=roundDamage({...solo,damage:[{...split,operators:split.operators.slice(0,1)}]},twins).units;
  assert.deepEqual(one.map(u=>[u.name,u.damage,u.included]),[['b',200,undefined],['a',undefined,undefined],['c',undefined,undefined]]);
}
{
  // 占全队比例：四个座位都有实测总伤害才显示；榜单与里程碑只是下限，单人局不显示。
  const seats=(...source)=>source.map((s,i)=>({seat:i+1,source:s,damage:s==='pending'?null:[210,390,200,200][i]}));
  const share=(meta,players)=>roundDamage({meta,damage:[{...dmg,players}]},boss).share;
  const multi={modeId:'mode_multi_normal',mySeat:1};
  assert.equal(share(multi,seats('settlement','settlement','settlement','settlement')),0.21);
  assert.equal(share(multi,seats('reported','reported','reported','reported')),0.21);
  assert.equal(share(multi,seats('reported','ranking','reported','reported')),null);
  assert.equal(share(multi,seats('reported','reported','reported','pending')),null);
  assert.equal(share({...multi,modeId:'mode_single_19'},seats('reported','reported','reported','reported')),null);
  // R14 没有结算：全队共用血条，击杀后以 Boss 总血量为全队伤害；未确认击杀则不给比例。
  const r14=(extra)=>roundDamage({meta:multi,damage:[{...dmg,players:seats('reported','milestone','milestone','reported'),...extra}]},boss).share;
  assert.equal(r14({defeated:true,bossMaxHp:840}),0.25);
  assert.equal(r14({defeated:true,bossMaxHp:200}),1,'溢出伤害不超过 100%');
  assert.equal(r14({defeated:false,bossMaxHp:840}),null);
  assert.equal(r14({defeated:true,bossMaxHp:null}),null);
}
dmg.endedAt=null;
assert.equal(analyze().units[0].dps,undefined);
dmg.players[0].source='milestone';
assert.equal(analyze().total,null);
dmg.partial=true;
assert.equal(analyze().units[0].damage,undefined);
{
  assert.deepEqual([[1,2,3,5],[7],[1,2,3,4,5,6,7,8,9,10,11]].map(roundSpans),['R1–R3、R5','R7','R1–R11']);
  const late=localMatch(rec,{missing:[1,2,3]}),full=localMatch(rec,{missing:[],modeId:'mode_multi_normal'});
  assert.deepEqual([late.missing,full.missing],[[1,2,3],undefined]);
  assert.equal(blankReason(late,[],'leaks'),'没有录到 R1–R3，无法统计整局');
  const rows=[{number:4,leaks:0,expenses:[1]},{number:5},{number:14,source:{isBoss:true},expenses:[1]}];
  assert.equal(blankReason(full,rows,'leaks'),'R5 没有完整的结算记录，无法统计整局');
  assert.equal(blankReason(full,rows,'expenses'),'R5 资金待核对，无法统计整局');
  assert.equal(blankReason(full,[],'leaks'),undefined,'还在读取时不说明原因');
  assert.equal(blankReason({...full,file:undefined},rows,'leaks'),undefined,'仅森空岛概要');
}
console.log('PASS settled HP, assistance scope, shop grouping and per-seat boss damage');

const paired = {...row,mode:'单人',ts:1_000_000,durationMs:120000,spent:416,max:15,
  bonds:[{id:'a',name:'精准',stack:968},{id:'b',name:'远见',stack:826}]};
const result={id:'test',passRound:15,startTs:1_000_100,endTs:1_120_500,modeCode:'SINGLE',
  success:true,coinCost:416,bonds:[{id:'a',name:'精准',layer:999},{id:'b',name:'远见',layer:826}]};
const merged=withOfficial([paired],[result]);
assert.equal(merged.length,1);
assert.equal(merged[0].bonds[0].stack,968);
assert.equal(merged[0].official.bonds[0].layer,999);
// 进了 R15 但隐秘未通过：本地 max=15，森空岛 passRound=14 且 success=true，应正确合并并保留 secretFailed。
{
  const secretMissed = withOfficial(
    [{ ...paired, result: 'win', secretFailed: true }],
    [{ ...result, passRound: 14, success: true }],
  );
  assert.equal(secretMissed.length, 1);
  assert.equal(secretMissed[0].result, 'win');
  assert.equal(secretMissed[0].secretFailed, true);
  assert.equal(secretMissed[0].official?.passRound, 14);
  // 负例：非 secretFailed 的 R15 通关、R14 失败局、差 2 回合、以及官方已确认击杀隐秘/结果未知均不应走 passRound+1 合并。
  assert.equal(withOfficial([paired], [{ ...result, passRound: 14, success: true }]).length, 2);
  assert.equal(withOfficial([{ ...paired, result: 'win', secretFailed: true }], [{ ...result, passRound: 14, success: false }]).length, 2);
  assert.equal(withOfficial([{ ...paired, result: 'win', secretFailed: true }], [{ ...result, passRound: 13, success: true }]).length, 2);
  assert.equal(withOfficial([{ ...paired, result: 'win', secretFailed: true }], [{ ...result, passRound: 14, success: true, secretKilled: true }]).length, 2);
  assert.equal(withOfficial([{ ...paired, result: 'win', secretFailed: true }], [{ ...result, passRound: 14, success: true, unknownResult: true }]).length, 2);
  // 同回合合并时若官方确认击杀隐秘或判定失败，应清除矛盾的 secretFailed。
  const officialKilled = withOfficial(
    [{ ...paired, result: 'win', secretFailed: true }],
    [{ ...result, passRound: 15, success: true, secretKilled: true }],
  );
  assert.equal(officialKilled.length, 1);
  assert.equal(officialKilled[0].secretFailed, undefined);
  const officialLost = withOfficial(
    [{ ...paired, result: 'win', secretFailed: true }],
    [{ ...result, passRound: 15, success: false }],
  );
  assert.equal(officialLost.length, 1);
  assert.equal(officialLost[0].result, 'loss');
  assert.equal(officialLost[0].secretFailed, undefined);
}
assert.equal(withOfficial([paired],[{...result,coinCost:450}]).length,2);
assert.equal(withOfficial([paired],[{...result,startTs:0,endTs:0}]).length,2);
assert.equal(withOfficial([paired,{...paired,id:'second'}],[result]).length,3);
assert.equal(withOfficial([paired],[result,{...result,id:'second'}]).length,3);
assert.equal(withOfficial([],[result])[0].file,undefined);
assert.equal(localMatch(rec,{interrupted:true,cleared:true}).result,'unknown');
// 旧版森空岛缓存无 initiator 字段时，通过 strategyId 反查 bands.json 还原策略名（确保图标展示且与本地局合并）。
assert.equal(resolveSklandStrategy({ initiator: '', strategyId: 'band_cannot', strategyName: '利滚利' }), '坎诺特');
assert.equal(resolveSklandStrategy({ initiator: '', strategyId: 'band_prepfin', strategyName: '强制休整' }), '苏苏洛');
assert.equal(resolveSklandStrategy({ initiator: '阿米娅', strategyId: 'band_amiya', strategyName: '众志合一' }), '阿米娅');
assert.equal(resolveSklandStrategy({ initiator: '追随者们', strategyId: 'band_random', strategyName: '好多委托！' }), '“追随者们”');
assert.equal(resolveSklandStrategy({ initiator: '', strategyId: 'band_random', strategyName: '好多委托！' }), '“追随者们”');
assert.equal(resolveSklandStrategy({ initiator: '', strategyId: 'band_unknown_new', strategyName: '新策略' }), '新策略');
assert.equal(withOfficial([], [{ ...result, strategyId: 'band_cannot', initiator: '', strategyName: '利滚利' }])[0].strategy, '坎诺特');
// 本地策略名误记时，合并到森空岛官方记录后以官方 strategyId 规范名校准。
assert.equal(
  withOfficial([{ ...paired, strategy: '苏苏洛' }], [{ ...result, strategyId: 'band_random', initiator: '追随者们', strategyName: '好多委托！' }])[0].strategy,
  '“追随者们”',
);
// “追随者们”复盘：每个回合（含 R1）标注当回合抽选的指令，而非策略切换。
{
  const [r1] = roundsOf({
    meta: { modeId: 'mode_multi_normal', mySeat: 4 },
    strategy: { initialBandId: 'band_random', band: '“追随者们”', name: '好多委托！', switched: [] },
    rounds: [{
      round: 1, isBoss: false, preBattleState: { board: [], bench: [] },
      summary: { activeBonds: [], commandBand: '苏苏洛', commandName: '强制休整' },
      changes: { decisions: [], newElites: [], newEquips: [], commandChanged: null },
    }],
  });
  assert.deepEqual(r1.notes, ['指令 · 苏苏洛']);
  const [r1ViaOfficial] = roundsOf({
    meta: { modeId: 'mode_multi_normal', mySeat: 4 },
    strategy: { band: '苏苏洛', name: '强制休整', switched: [] },
    rounds: [{
      round: 1, isBoss: false, preBattleState: { board: [], bench: [] },
      summary: { activeBonds: [], commandBand: '苏苏洛', commandName: '强制休整' },
      changes: { decisions: [], newElites: [], newEquips: [], commandChanged: '苏苏洛' },
    }],
  }, true);
  assert.deepEqual(r1ViaOfficial.notes, ['指令 · 苏苏洛']);
  assert.equal(
    withOfficial([{ ...paired, strategy: '本地已识别新策略' }], [{ ...result, strategyId: 'band_future_999', initiator: '', strategyName: '未知策略' }])[0].strategy,
    '本地已识别新策略',
  );
}
console.log('PASS source pairing, conflicting costs, ambiguous matches, interruptions and settlement isolation');
{
 const g=(result,mode,difficulty,strategy,bonds=[])=>({result,mode,difficulty,strategy,bonds});
 const top=localHighlights([
  g('win','单人','规程等级 9','复奏',[{name:'精准',stack:968}]), g('unknown','联机','终极模拟','老鲤'),
  g('win','单人','规程等级 19','复奏',[{name:'灵巧',stack:null}]), g('loss','联机','终极模拟','老鲤',[{name:'炎',stack:500}]),
  g('win','联机','险境模拟','复奏')]);
 assert.deepEqual([top.favorite,top.stack.name,top.streak],['复奏','精准',2]);
 assert.deepEqual(localHighlights([]),{favorite:undefined,stack:null,streak:0});
 console.log('PASS local profile highlights: favorite strategy, top stack, streak');
}
{
 // 界面目录会完整打进每个增量补丁（上限 5 MiB），图片只能放在 assets/。
 const root=new URL('../',import.meta.url),files=dir=>fs.readdirSync(new URL(dir,root),{recursive:true}).map(String);
 assert.deepEqual(files('ui/').filter(f=>/\.(webp|png|jpe?g|gif|avif)$/i.test(f)),[]);
 // 回放嵌在复盘页里，复盘样式不能漏进去。
 for(const f of files('ui/studio/career/').filter(f=>f.endsWith('.css'))){
  const css=fs.readFileSync(new URL('ui/studio/career/'+f.replaceAll('\\','/'),root),'utf8');
  assert.deepEqual((css.match(/@scope[^{]*/g)??[]).filter(h=>h.trim()!=='@scope (.career) to (.st-replay)'),[],f);
 }
 const bands=JSON.parse(fs.readFileSync(new URL('ui/studio/career/bands.json',root),'utf8'));
 assert.deepEqual([...new Set(Object.values(bands))].map(id=>id+'.webp').sort(),files('assets/strategy-icons/').sort());
 assert(fs.existsSync(new URL('assets/career/season.webp',root)));
 console.log('PASS career images live in assets and every strategy has an icon');
}
