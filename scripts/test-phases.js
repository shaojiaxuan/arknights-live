/** 五份真实录包 + 截断/乱序边界：npm run build && node scripts/test-phases.js */
const assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path');
const {LiveEngine,computeRoundMarks,detectSeat}=require('../dist/engine/engine');
const {ReplayController}=require('../dist/main/replay-controller');
const {loadChessData}=require('../dist/engine/chess');
const {readRecord}=require('../dist/engine/record');
const {parseGamePhase,parsePlayerState,parseChessSyncTail}=require('../dist/engine/parsers');
const {listAllTestRecords,listPublicFixtureRecords,resolveFixtureRecord}=require('./record-helper');
const root=path.resolve(__dirname,'..');
const expected={2:'prep',3:'prep',4:'battle',5:'assist',6:'battle',7:'result'};
let packets=0,waiting=0,results=0,viewResets=0;
for(const meta of listAllTestRecords()){
 const file=meta.name+'.jsonl';
 const {frames}=readRecord(meta.file);
 const engine=new LiveEngine(loadChessData(root),detectSeat(frames),true);
 const checkpoints=[];let finishedRound=null;
 for(const f of frames){
  const before=engine.snapshot();const steps=engine.push(f);const s=(f.t-frames[0].t)/1000;
  if(f.dir==='s2c'&&f.msg===302&&expected[f.data[1]]){
   packets++;assert.equal(engine.current.phase,expected[f.data[1]],file+' @'+s);
   assert.equal(engine.current.round,f.data[2]);
   checkpoints.push([s,engine.current.round,engine.current.phase]);
   if(expected[f.data[1]]==='battle'&&before.phase==='prep'&&before.viewingSeat!==null){
    viewResets++;assert.equal(engine.current.viewingSeat,null,file+' 开战自动回到主视角');
    for(const step of steps.filter(step=>step.state.phase==='battle'))assert.equal(step.state.viewingSeat,null);
   }
  }
  if(f.dir==='c2s'&&f.msg===311&&before.phase==='battle'&&f.data[0]===before.round){
   waiting++;finishedRound=before.round;
   assert.equal(engine.current.phase,'waiting');
   assert(!steps.some(s=>s.kind==='result'),'自己打完不能直接生成最终结果');
   if(file.startsWith('2026-11-23')&&f.data[0]===2)assert.equal(s,156.58);
  }
  for(const step of steps.filter(s=>s.kind==='result')){
   results++;assert.equal(step.state.phase,'result');
   assert.equal(step.state.round,Number(step.label.match(/第 (\d+) 回合/)[1]));
   assert(f.dir==='s2c'&&[302,306].includes(f.msg),'只在休整/结算边界生成结果');
   if(finishedRound!==null)assert.equal(step.state.round,finishedRound);
   finishedRound=null;
   if(file.startsWith('2026-11-23')&&step.state.round===12){
    assert.equal(s,2046.943);assert.equal(step.state.hp,21);assert.equal(step.state.battle.loss,4);
   }
  }
  if(file.startsWith('2026-11-23')){
   const points={94.28:'prep',129.378:'battle',156.58:'waiting',177.274:'assist',2178.133:'battle',2231.073:'waiting',2258.827:'assist',2793.291:'result'};
   if(points[s])assert.equal(engine.current.phase,points[s],file+' @'+s);
  }
 }
 console.log('PASS '+file+': '+checkpoints.length+' explicit phase boundaries');
}

assert(viewResets>0,'真实录包覆盖观战队友时进入作战');
const make=()=>new LiveEngine(loadChessData(root),1,true);
let now=1000;
function push(e,msg,data,dir='s2c'){now+=10;return e.push({t:now,dir,msg,data});}
const phase=(code,round=1)=>{const b=Buffer.alloc(11);b[0]=1;b[1]=code;b[2]=round;return b;};
const player=(hp,state,seat=1)=>{const b=Buffer.alloc(16);b.writeUInt16BE(1);b[2]=seat;b[7]=hp;b[8]=state;return b;};
const report=(round=1)=>{const b=Buffer.alloc(8);b[0]=round;return b;};
for(const battleCode of [4,6,null]){
 const watching=make();
 if(battleCode!==null)push(watching,302,phase(3));
 else {
  const initialSnapshot=Buffer.alloc(14);initialSnapshot[0]=1;initialSnapshot[3]=1;
  push(watching,306,initialSnapshot);
 }
 const teammateSnapshot=Buffer.alloc(14);teammateSnapshot[0]=2;teammateSnapshot[3]=1;
 push(watching,355,Buffer.from([2]),'c2s');push(watching,306,teammateSnapshot);
 assert.equal(watching.viewing,2);
 const started=battleCode===null?push(watching,339,Buffer.alloc(8),'c2s'):push(watching,302,phase(battleCode));
 assert.equal(watching.current.phase,'battle');assert.equal(watching.viewing,null);
 assert(started.some(step=>step.kind==='phase'&&step.state.phase==='battle'&&step.state.viewingSeat===null));
 assert.equal(watching.viewSeat,null,'清除开战前的观战请求');
 push(watching,355,Buffer.from([2]),'c2s');push(watching,306,teammateSnapshot);
 assert.equal(watching.viewing,2,'开战后主动观战仍可更新状态');
 if(battleCode!==null)push(watching,302,phase(battleCode));
 else push(watching,339,Buffer.alloc(8),'c2s');
 assert.equal(watching.viewing,2,'重复开战同步不清除之后的主动观战');
 const ownSnapshot=Buffer.from(teammateSnapshot);ownSnapshot[0]=1;
 push(watching,306,ownSnapshot);assert.equal(watching.viewing,null);
}
console.log('PASS spectating resets on normal/Boss/fallback battle entry and preserves later view changes');
const e=make();push(e,310,player(30,2));push(e,302,phase(3));
push(e,339,Buffer.alloc(8),'c2s');assert.equal(e.current.phase,'prep','明确休整期间的迟到上报不能触发开战');
push(e,302,phase(4));push(e,335,Buffer.alloc(9),'c2s');push(e,337,Buffer.alloc(4),'c2s');
assert.deepEqual(push(e,302,phase(4)),[],'重复阶段不重复出日志');
push(e,311,report(),'c2s');assert.equal(e.current.phase,'waiting');
push(e,335,Buffer.alloc(9),'c2s'); // 自己打完后再来的上报不污染自己的统计。
push(e,310,player(28,5));assert.equal(e.current.phase,'waiting');
now+=240000;assert(!push(e,1,Buffer.alloc(0)).some(s=>s.kind==='result'),'四分钟等待不作超时结算');
push(e,302,phase(5));push(e,310,player(26,5));assert.equal(e.current.phase,'assist');
assert(!push(e,311,report(),'c2s').length,'重复完成包不能把协防退回等待');
push(e,310,player(0,5));assert.equal(e.current.hp,0);assert.equal(e.current.phase,'assist');
const closed=push(e,302,phase(3,2)).filter(s=>s.kind==='result');
assert.equal(closed.length,1);assert.equal(closed[0].state.round,1);
assert.deepEqual(closed[0].state.battle,{kills:1,leaks:1,loss:30});
assert.equal(e.current.phase,'prep');assert.equal(e.current.round,2);
assert(!push(e,302,phase(3,2)).some(s=>s.kind==='result'));

// 漏掉 311 时由本机 310 state=5 识别完成；队友完成不影响本机。
const missing=make();push(missing,310,player(25,2));push(missing,302,phase(4));
push(missing,310,player(20,5,2));assert.equal(missing.current.phase,'battle');
push(missing,310,player(25,5));assert.equal(missing.current.phase,'waiting');
assert(push(missing,302,phase(7)).some(s=>s.kind==='result'));
assert.equal(missing.current.phase,'result','没有拥有表的全局 SETTLE 仍须生效');

// 中途采集只见到 306 时仍可保守兜底；379 从不作为开战依据。
const fallback=make();const snapshot=Buffer.alloc(14);snapshot[0]=1;snapshot[2]=25;snapshot[3]=1;snapshot[4]=1;
push(fallback,306,snapshot);push(fallback,379,Buffer.alloc(0));assert.equal(fallback.current.phase,'prep');
push(fallback,339,Buffer.alloc(8),'c2s');assert.equal(fallback.current.phase,'battle');
push(fallback,311,report(2),'c2s');assert.equal(fallback.current.phase,'battle','错回合完成包不能推进阶段');
for(const b of [Buffer.alloc(0),phase(255),phase(3).subarray(0,10)])assert.equal(parseGamePhase(b),null);
assert.deepEqual(parsePlayerState(player(30,5).subarray(0,15)),[]);
const invalid=player(30,5);invalid.writeUInt16BE(4);assert.deepEqual(parsePlayerState(invalid),[]);
console.log('PASS waiting/assistance boundaries, delayed HP, 0 HP, duplicates, missing 311, partial capture and malformed packets');

// R14/R15 Boss 关开战时间轴节点：覆盖真实录包、ReplayController.seekAt 跳转与各类边界条件。
const chessData=loadChessData(root);
const noopSim={reset(){},onEngineUpdate(){},recordBattleResult(){},noteBattleStart(){}};
let bossMarkRecords=0;
for(const meta of listPublicFixtureRecords()){
 const rec=readRecord(meta.file);
 const seat=detectSeat(rec.frames)??rec.header.seat;
 const marks=computeRoundMarks(rec.frames,chessData,seat);
 assert(!marks.some(m=>m.kind==='battle'&&m.round<14),meta.name+' R1-R13 不得生成开战节点');
 const m14=marks.find(m=>m.id==='14');
 const m14b=marks.find(m=>m.id==='14:battle');
 const m15=marks.find(m=>m.id==='15');
 const m15b=marks.find(m=>m.id==='15:battle');
 if(m15)assert(m14b,meta.name+' 进入 R15 前必须已生成 R14-开战节点');
 if(m14&&m14b){
  assert.equal(m14b.kind,'battle');
  assert.equal(m14b.label,'R14-开战');
  assert(m14b.t>m14.t,meta.name+' R14-开战时间戳应晚于 R14 休整');
  if(m15&&m15b){
   assert.equal(m15b.kind,'battle');
   assert.equal(m15b.label,'R15-开战');
   assert(m15.t>m14b.t&&m15b.t>m15.t,meta.name+' R14→R14开战→R15→R15开战 应严格递增');
   if(bossMarkRecords===0){
    const ctrl=new ReplayController(chessData,noopSim,()=>{});
    ctrl.open(rec);
    ctrl.seekAt(m14.t);
    assert.equal(ctrl.engine.current.round,14);
    assert.equal(ctrl.engine.current.phase,'prep');
    ctrl.seekAt(m14b.t);
    assert.equal(ctrl.engine.current.round,14);
    assert.equal(ctrl.engine.current.phase,'battle');
    ctrl.seekAt(m15.t);
    assert.equal(ctrl.engine.current.round,15);
    assert.equal(ctrl.engine.current.phase,'prep');
    ctrl.seekAt(m15b.t);
    assert.equal(ctrl.engine.current.round,15);
    assert.equal(ctrl.engine.current.phase,'battle');
   }
   bossMarkRecords++;
  }
 }
}
assert(bossMarkRecords>0,'至少一份测试录包应覆盖 R14/R15 Boss 关开战节点');

// 合成边界：1) R13 开战不生成；2) R14/R15 重复 code=6 去重；3) 仅有 R14 休整不生成开战；4) 中途从 R14 code=6 起录不生成重复 R14；5) 缺 302 靠 339 兜底进 battle 仍生成 R14-开战；6) pendingDecision 直进 Boss 开战不误发假休整；7) 断线重连 300 嵌 302 code=6 直进开战；8) skipBattle 仅快进 R1–R13，不快进 R14/R15 Boss 战。
const mkFrame=(t,msg,data,dir='s2c')=>({t,dir,msg,data});
const normalBossFrames=[
 mkFrame(1000,302,phase(3,13)),
 mkFrame(2000,302,phase(4,13)),
 mkFrame(3000,302,phase(3,14)),
 mkFrame(4000,302,phase(6,14)),
 mkFrame(4500,302,phase(6,14)),
 mkFrame(5000,302,phase(3,15)),
 mkFrame(6000,302,phase(6,15)),
 mkFrame(6500,302,phase(6,15)),
];
const normalMarks=computeRoundMarks(normalBossFrames,chessData,1);
assert.deepEqual(
 normalMarks.map(m=>[m.id,m.kind,m.label,m.t]),
 [
  ['13','round','R13',1000],
  ['14','round','R14',3000],
  ['14:battle','battle','R14-开战',4000],
  ['15','round','R15',5000],
  ['15:battle','battle','R15-开战',6000],
 ],
);

const prepOnlyMarks=computeRoundMarks([mkFrame(1000,302,phase(3,14))],chessData,1);
assert.deepEqual(prepOnlyMarks.map(m=>m.id),['14'],'R14 未开战时不得生成 14:battle');

const midBattleMarks=computeRoundMarks([mkFrame(1000,302,phase(6,14)),mkFrame(2000,302,phase(6,14))],chessData,1);
assert.deepEqual(midBattleMarks.map(m=>[m.id,m.kind,m.t]),[['14:battle','battle',1000]],'中途直进 R14 开战只生成一个 14:battle');

const r14Snap=Buffer.alloc(14);r14Snap[0]=1;r14Snap[2]=25;r14Snap[3]=14;r14Snap[4]=1;
const fallbackBossMarks=computeRoundMarks([
 mkFrame(1000,306,r14Snap,'s2c'),
 mkFrame(2500,339,Buffer.alloc(8),'c2s'),
],chessData,1);
assert.deepEqual(fallbackBossMarks.map(m=>[m.id,m.kind,m.t]),[['14','round',1000],['14:battle','battle',2500]],'缺 302 阶段头时兜底开战仍生成 14 与 14:battle');

const singleRec=readRecord(resolveFixtureRecord('fixture-v3_1_1-single-full.jsonl'));
const r14BattleReal=singleRec.frames.find(f=>f.dir==='s2c'&&f.msg===302&&f.data[1]===6&&f.data[2]===14);
assert(r14BattleReal,'公开录包应包含真实 R14 code=6 开战帧');
const decToBossMarks=computeRoundMarks([
 mkFrame(1000,302,phase(2,14)),
 {t:2000,dir:'s2c',msg:302,data:r14BattleReal.data},
],chessData,singleRec.header.seat);
assert.deepEqual(
 decToBossMarks.map(m=>[m.id,m.kind,m.t]),
 [['14:decision','decision',1000],['14:battle','battle',2000]],
 'pendingDecision 直接跳入携带 Boss 波次的 code=6 时不得误发假休整节点',
);

const f300=singleRec.frames.find(f=>f.dir==='s2c'&&f.msg===300);
const origTail=parseChessSyncTail(f300.data);
assert(origTail,'公开录包 300 帧应包含尾部同步段');
const head300=f300.data.subarray(0,f300.data.length-origTail.length);
const reconnect300=Buffer.concat([head300,r14BattleReal.data]);
const reconnectMarks=computeRoundMarks([
 mkFrame(1000,300,reconnect300),
 mkFrame(2000,300,reconnect300),
],chessData,singleRec.header.seat);
assert.deepEqual(
 reconnectMarks.map(m=>[m.id,m.kind,m.t]),
 [['14:battle','battle',1000]],
 '断线重连 300 嵌 R14 code=6 应直接生成唯一 14:battle',
);

// skipBattle 默认开启时：R13 battle 正常触发 26× 快进，R14 Boss battle 保持正常播放流速不触发快进
const skipCtrl=new ReplayController(chessData,noopSim,()=>{});
const skipRec={
 file:'synthetic-skip.jsonl',
 header:{createdAt:'2026-12-27T00:00:00Z',seat:1,source:'test'},
 duration:60000,
 frames:[
  mkFrame(1000,302,phase(4,13)),
  mkFrame(30000,302,phase(3,14)),
  mkFrame(40000,302,phase(6,14)),
  mkFrame(61000,302,phase(7,15)),
 ],
};
skipCtrl.open(skipRec);
skipCtrl.seekAt(1000);
skipCtrl.playing=true;
skipCtrl.lastTickAt=Date.now()-100;
skipCtrl.baseWall=Date.now()-100;
skipCtrl.tick();
assert.equal(skipCtrl.skipping,true,'R13 battle 在 skipBattle=true 时应触发快进');
skipCtrl.seekAt(40000);
skipCtrl.playing=true;
skipCtrl.lastTickAt=Date.now()-100;
skipCtrl.baseWall=Date.now()-100;
skipCtrl.tick();
assert.equal(skipCtrl.skipping,false,'R14 Boss battle 在 skipBattle=true 时不应被跳过快进');
assert.equal(skipCtrl.engine.current.round,14);
assert.equal(skipCtrl.engine.current.phase,'battle');
console.log('PASS Boss R14/R15 battle marks (real records, seekAt, dedup, prep-only, mid-battle, fallback, reconnect, skipBattle):',bossMarkRecords);
console.log(JSON.stringify({packets,waiting,results,viewResets,bossMarkRecords}));
