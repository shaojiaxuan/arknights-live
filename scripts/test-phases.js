/** 五份真实录包 + 截断/乱序边界：npm run build && node scripts/test-phases.js */
const assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path');
const {LiveEngine,detectSeat}=require('../dist/engine/engine');
const {loadChessData}=require('../dist/engine/chess');
const {readRecord}=require('../dist/engine/record');
const {parseGamePhase,parsePlayerState}=require('../dist/engine/parsers');
const {listAllTestRecords}=require('./record-helper');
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
console.log(JSON.stringify({packets,waiting,results,viewResets}));
