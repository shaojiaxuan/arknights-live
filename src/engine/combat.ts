/** act3 Boss 固定步消息；所有计数按边界读取，完整校验后才交给统计器。 */
import { ChessData, SeatChessResolver, chessName } from './chess';
import { PlayerBondTable } from './bonds';
import { BossDamageClock } from './boss-clock';
export interface CombatAction { op: number; params: number[] }
export interface CombatPacket { seq: number; sender:number|null; duration: number | null; actions: CombatAction[] }

function readCombatPacketAt(p: Buffer, start: number, down: boolean): { packet: CombatPacket; end: number } | null {
  const minLen = down ? 10 : 7;
  if (start + minLen > p.length || (!down && (p[start + 4] < 1 || p[start + 4] > 4))) return null;
  const seq = p.readInt32BE(start), duration = down ? p.readInt32BE(start + 4) : null;
  if (seq < 0 || (duration != null && (duration < 0 || duration > 10000))) return null;
  let off = start + (down ? 8 : 5);
  const count = p.readUInt16BE(off); off += 2;
  if (count > Math.floor((p.length - off) / 3)) return null;
  const actions: CombatAction[] = [];
  for (let i = 0; i < count; i++) {
    if (off + 3 > p.length) return null;
    const op = p[off++], n = p.readUInt16BE(off); off += 2;
    if (n > 4096 || off + 4 * n > p.length) return null;
    const params = Array.from({length:n}, (_,j) => p.readInt32BE(off + 4*j));
    off += 4*n;
    if ((!down && op === 3 && (n !== 4 || params[0] < 0 || params[2] < 0 || params[2] > 3 || params[3] < -1 || params[3] === 0 || params[3] > 4)) ||
        (down && op === 8 && (n < 2 || params[0] < 0 || params[1] < 1 || params[1] > 2)) ||
        (down && op === 20 && (n > 9 || n % 3 !== 0 || Array.from({length:n/3},(_,i)=>3*i).some(j => params[j] < 1 || params[j] > 4 || params[j+1] < 1 || params[j+2] < 0)))) return null;
    actions.push({op, params});
  }
  return { packet: { seq, sender: down ? null : p[start + 4], duration, actions }, end: off };
}

export function parseCombatPacket(p: Buffer, down: boolean): CombatPacket | null {
  const parsed = readCombatPacketAt(p, 0, down);
  return parsed && parsed.end === p.length ? parsed.packet : null;
}

/** s2c 344：断线重连/追帧时的批量固定步下行包（u16 数量 + 连续若干条下行 CombatPacket）。 */
export function parseCombatBatch(p: Buffer): CombatPacket[] | null {
  if (p.length < 2) return null;
  const count = p.readUInt16BE(0);
  if (count > 256) return null;
  let off = 2;
  const packets: CombatPacket[] = [];
  for (let i = 0; i < count; i++) {
    const parsed = readCombatPacketAt(p, off, true);
    if (!parsed) return null;
    packets.push(parsed.packet);
    off = parsed.end;
  }
  return off === p.length ? packets : null;
}

const BOSS_MILESTONE_RATIOS: Readonly<Record<number, number>> = { 7: 0.2, 8: 0.5, 9: 0.8 };

/**
 * s2c 366：局内战报播报包；其中 code = 7 / 8 / 9 表示某座位对当前 Boss 的累计伤害达到
 * Boss 总血量的 20% / 50% / 80% 里程碑。完整校验后续两个列表边界后返回。
 */
export function parseBossMilestone(p: Buffer): { seat: number; ratio: number } | null {
  if (p.length < 7) return null;
  const seat = p[0];
  const code = p.readInt16BE(1);
  const ratio = BOSS_MILESTONE_RATIOS[code];
  if (seat < 1 || seat > 4 || ratio == null) return null;
  let off = 3;
  const strCount = p.readUInt16BE(off); off += 2;
  if (strCount > 32) return null;
  for (let i = 0; i < strCount; i++) {
    if (off + 2 > p.length) return null;
    const len = p.readUInt16BE(off); off += 2;
    if (len > 256 || off + len > p.length) return null;
    off += len;
  }
  if (off + 2 > p.length) return null;
  const intCount = p.readUInt16BE(off); off += 2;
  if (intCount > 64 || off + 4 * intCount !== p.length) return null;
  return { seat, ratio };
}

export interface BossView {
  teamHp?: number;
  round: number; id: string; name: string; enemyId: string; hidden: boolean;
  hp: number | null; maxHp: number | null; enemyTotal: number | null;
  enemies: Array<{ id: string; count: number; group?: number; actionIndex?: number }>;
  groups: Array<{group:number; seats:number[]}>;
}

/** 302 尾部 bossRoundDetail：[present,hidden,string,hp:u16,groups]，hp 是队伍生命。
 * 后面的 bossBattleInfo 才有共享 Boss 血量，不能把队伍生命当 Boss HP。
 */
export function parseBossDetail(p: Buffer): {id:string; hidden:boolean; teamHp:number; groups:BossView['groups']; hp:number|null; enemyTotal:number|null; enemies:BossView['enemies']} | null {
  if (p.length < 11 || ![14,15].includes(p[2]) || ![3,6,104].includes(p[1])) return null;
  let found: ReturnType<typeof parseBossDetail> = null;
  for (let at = 11; at + 14 < p.length; at++) {
    if (p[at] !== 1 || p[at+1] > 1) continue;
    const len = p.readUInt16BE(at+2), start = at+4;
    if (len < 6 || len > 16 || start+len+4 > p.length) continue;
    const id = p.toString('ascii', start, start+len);
    if (!/^boss_\d+$/.test(id)) continue;
    let off = start+len+2;
    const count = p.readUInt16BE(off); off += 2;
    if (count < 1 || count > 2) continue;
    const groups: BossView['groups'] = [], seen = new Set<number>();
    let valid = true;
    for (let i=0; i<count; i++) {
      if (off+3 > p.length) {valid=false;break;}
      const group=p[off++], n=p.readUInt16BE(off); off+=2;
      if (group<1 || group>2 || groups.some(g=>g.group===group) || n<1 || n>2 || off+n>p.length) {valid=false;break;}
      const seats = [...p.subarray(off,off+n)]; off+=n;
      if (seats.some(s=>s<1 || s>4 || seen.has(s))) {valid=false;break;}
      seats.forEach(s=>seen.add(s)); groups.push({group,seats});
    }
    if (!valid || off+6>p.length || p.subarray(off,off+5).some(x=>x!==0) || p[off+5]>1) continue;
    let hp: number|null=null, enemyTotal: number|null=null;
    const enemies:BossView['enemies']=[];
    if (p[off+5]===1) {
      off+=6;
      if (off+9>p.length || !groups.some(g=>g.group===p[off])) continue;
      hp=p.readInt32BE(off+1); enemyTotal=p.readUInt16BE(off+5);
      if (hp<0) continue;
      const count=p.readUInt16BE(off+7);off+=9;
      if(count>500)continue;
      const instances=new Set<number>();
      for(let i=0;i<count;i++) {
        if(off+3>p.length) {valid=false;break;}
        const group=p[off++],len=p.readUInt16BE(off);off+=2;
        if(!groups.some(g=>g.group===group)||len>128||off+len+7>p.length){valid=false;break;}
        const id=p.toString('ascii',off,off+len);off+=len;
        if(!/^enemy_[0-9a-z_]+$/.test(id)||p.readUInt32BE(off+1)!==0){valid=false;break;}
        // 当前赛季 actionIndex:u8 + 四个零字段 + 实例数:u16BE。
        const actionIndex=p[off];
        off+=5;const n=p.readUInt16BE(off);off+=2;
        if(off+4*n>p.length){valid=false;break;}
        for(let j=0;j<n;j++) {
          const inst=p.readUInt32BE(off);off+=4;
          if(!inst||instances.has(inst))valid=false;
          instances.add(inst);
        }
        enemies.push({id,count:n,group,actionIndex});
      }
      if(!valid||off+2>p.length||p.readUInt16BE(off)>4)continue;
    }
    if (found) return null;
    found={id,hidden:p[at+1]===1,teamHp:p.readUInt16BE(start+len),groups,hp,enemyTotal,enemies};
  }
  return found;
}

export interface DamageOperator {
  key:string; seat:number|null; chess:number|null; unitId?:number|null; name:string; avatar:string;
  standInFor?:string;
  damage:number; reported:number; ranking:number; hits:number;
}
export interface DamagePlayer {
  seat:number;
  damage:number|null;
  source:'reported'|'ranking'|'milestone'|'settlement'|'pending';
  /** s2c 366 血线里程碑最高占比（0.2 / 0.5 / 0.8），未触发为 null */
  milestoneRatio?: number | null;
}
export interface DamageEvent {at:number; seq:number; seat:number|null; attacker:number; name:string; damage:number; source:number}
export interface DamageRound {
  round:number; startedAt:number|null; endedAt:number|null; partial:boolean;
  /** 从开始出怪调度到当前、击杀或战斗结束的估算游戏秒，仅用于 DPS。 */
  dpsSeconds: number | null;
  reports:number; players:DamagePlayer[]; operators:DamageOperator[]; recent:DamageEvent[];
  serverTop:Array<{seat:number;chess:number;damage:number}>;
  /** 本回合观测到的共享 Boss 满血上限（用于将 366 血线里程碑换算为伤害下限） */
  bossMaxHp?: number | null;
  /** 302 终局结算包确认的 Boss 击杀状态（true=击杀 / false=未击杀 / null=未结算） */
  defeated?: boolean | null;
}

export class DamageTracker {
  readonly rounds: DamageRound[] = [];
  readonly events: Array<DamageEvent & {round:number}> = [];
  private units = new Map<number, {seat:number; chess:number}>();
  private seen = new Map<string, Set<number>>();
  private readonly clocks = new Map<number, BossDamageClock>();
  private observed = new Map<number, Set<number>>();
  /** 记录每回合每个 (seat, chess) 在 s2c op=20 榜单中观测到的最高汇总伤害，防止多实例拆分后漏算中途入局下限或重复叠加。 */
  private serverTopChessMax = new Map<string, number>();
  constructor(private data:ChessData, private resolver?:SeatChessResolver) {}
  setData(data: ChessData): void { this.data = data; }
  setResolver(resolver?: SeatChessResolver): void { this.resolver = resolver; }

  rememberTeam(p:Buffer, players:PlayerBondTable[]):void {
    for (const player of players) {
      if (player.shelf == null) continue;
      let off=player.shelf+2+5*p[player.shelf];
      const n=p.readUInt16BE(off); off+=2;
      // players 来自完整拥有表、布局与盟约表校验；未知装备不阻断干员身份读取。
      for(let i=0;i<n;i++) {
        const id=p.readUInt32BE(off), equips=p.readUInt16BE(off+4), chess=p.readUInt16BE(off+6+4*equips);
        this.units.set(id,{seat:player.seat,chess}); off+=11+4*equips;
      }
    }
  }

  ensure(round:number, at:number, battle:boolean):DamageRound {
    let row=this.rounds.find(r=>r.round===round);
    if(!row) {
      row={round,startedAt:battle?at:null,endedAt:null,partial:battle,reports:0,dpsSeconds:null,
        players:[1,2,3,4].map(seat=>({seat,damage:null,source:'pending',milestoneRatio:null})),operators:[],recent:[],serverTop:[],
        bossMaxHp:null,defeated:null};
      this.rounds.push(row);
      if (round === 14 || round === 15) this.clocks.set(round, new BossDamageClock(round));
    } else if(battle && row.startedAt===null) {row.startedAt=at;row.partial=false;}
    return row;
  }

  finish(row: DamageRound, at: number): void {
    row.endedAt = at;
    row.dpsSeconds = row.partial ? null : this.clocks.get(row.round)?.seconds(true) ?? null;
  }

  setBossMaxHp(round:number, maxHp:number|null):void {
    if(maxHp==null || !(maxHp>0)) return;
    const row=this.rounds.find(r=>r.round===round);
    if(!row) return;
    if(row.bossMaxHp!=null && maxHp<=row.bossMaxHp) return;
    row.bossMaxHp=maxHp;
    this.recalculate(row);
  }

  applyMilestone(round:number, seat:number, ratio:number):boolean {
    if(seat<1 || seat>4 || !(ratio>0)) return false;
    const row=this.rounds.find(r=>r.round===round);
    if(!row) return false;
    const player=row.players.find(p=>p.seat===seat);
    if(!player) return false;
    if((player.milestoneRatio ?? 0) >= ratio) return false;
    player.milestoneRatio=ratio;
    this.recalculate(row);
    return true;
  }

  private createOperator(seat:number|null, chess:number|null, unitId:number|null, key:string, fallback:string):DamageOperator {
    let name=fallback, avatar='';
    let standInFor: string | undefined;
    if(chess!==null) {
      if(this.resolver) {
        const info=this.resolver(seat,chess);
        name=info.name; avatar=info.av; standInFor=info.standInFor;
      } else {
        const diy=this.data.charIds.get(chess)?.match(/chess_char_(\d+)_diy(\d+)/);
        name=chessName(this.data,chess);
        avatar=this.data.avatars.get(chess)??(diy?this.data.diySlotChar.get(`${diy[1]}:${diy[2]}`)??'':'');
      }
    }
    return {
      key,seat,chess,...(unitId!=null?{unitId}:{}),name,avatar,...(standInFor?{standInFor}:{}),
      damage:0,reported:0,ranking:0,hits:0,
    };
  }

  private operator(row:DamageRound, seat:number|null, chess:number|null, fallback:string, unitId:number|null=null):DamageOperator {
    if(chess!==null && unitId!=null) {
      let op=row.operators.find(o=>o.seat===seat && o.chess===chess && o.unitId===unitId);
      if(op) return op;
      // 若此前 op=20 先创建了未绑定实体的榜单占位，将其绑定给首个出现的实体，避免重复条目。
      const unbound=row.operators
        .filter(o=>o.seat===seat && o.chess===chess && o.unitId==null && o.reported===0)
        .sort((a,b)=>b.ranking-a.ranking)[0];
      if(unbound) {
        unbound.unitId=unitId;
        unbound.key=`${seat}:${chess}#${unitId}`;
        return unbound;
      }
      // 同一座位出现第 2 只及以上同棋子实体时，若首只曾继承单槽汇总榜单 ranking，归零其单槽 ranking，
      // 改由各实体精确 reported 独立统计，座位下限仍由 serverTopChessMax 在 recalculate 中兜底。
      const existingBound=row.operators.filter(o=>o.seat===seat && o.chess===chess && o.unitId!=null);
      if(existingBound.length===1) {
        const first=existingBound[0];
        const topSlots=row.serverTop.filter(r=>r.seat===seat && r.chess===chess).length;
        if(topSlots<=1 && first.reported>0 && first.ranking>first.reported) {
          first.ranking=0;
          first.damage=first.reported;
        }
      }
      const key=`${seat}:${chess}#${unitId}`;
      op=this.createOperator(seat,chess,unitId,key,fallback);
      row.operators.push(op);
      return op;
    }
    const key=`${seat}:${chess ?? fallback}`;
    let op=row.operators.find(o=>o.key===key);
    if(!op) {
      op=this.createOperator(seat,chess,null,key,fallback);
      row.operators.push(op);
    }
    return op;
  }

  apply(round:number, packet:CombatPacket, down:boolean, at:number):boolean {
    const row=this.rounds.find(r=>r.round===round);
    if(!row) return false;
    const key=`${round}:${down}:${packet.sender}`, seen=this.seen.get(key)??new Set<number>();
    if(seen.has(packet.seq)) return false;
    if(down && !seen.size) row.partial=packet.seq>0;
    seen.add(packet.seq);this.seen.set(key,seen);
    if (down && !row.partial) {
      const clock = this.clocks.get(round);
      const finished = row.endedAt !== null;
      clock?.observe(packet, finished);
      row.dpsSeconds = clock?.seconds(finished) ?? null;
    }
    let changed=false;
    for(const action of packet.actions) {
      const p=action.params;
      if(!down && action.op===3) {
        if(!p[0]) continue;
        const known=this.units.get(p[1]), seat=p[3]>=1?p[3]:null;
        const matched=p[2]===1 && known && known.seat===seat;
        const chess=matched ? known.chess : null;
        const unitId=matched ? p[1] : null;
        const label=p[2]===0?'其他来源':p[2]===2?'装置伤害':p[2]===3?'无来源干员':`未知干员 #${p[1]}`;
        const op=this.operator(row,seat,chess,label,unitId);
        op.reported+=p[0];op.hits++;op.damage=Math.max(op.reported,op.ranking);row.reports++;
        const event={at,seq:packet.seq,seat,attacker:p[1],name:op.name,damage:p[0],source:p[2]};
        row.recent.push(event);this.events.push({...event,round});
        if(row.recent.length>60)row.recent.splice(0,row.recent.length-60);
        const observed=this.observed.get(round)??new Set<number>();
        // 不能从记者座位、分组或没有上榜推断某玩家伤害为零。
        if(seat!==null)observed.add(seat);
        this.observed.set(round,observed); changed=true;
      } else if(down && action.op===20) {
        row.serverTop=Array.from({length:p.length/3},(_,i)=>{const j=i*3;return {seat:p[j],chess:p[j+1],damage:p[j+2]};});
        const grouped=new Map<string,{seat:number;chess:number;damages:number[]}>();
        for(const r of row.serverTop) {
          const gk=`${r.seat}:${r.chess}`;
          let g=grouped.get(gk);
          if(!g) { g={seat:r.seat,chess:r.chess,damages:[]}; grouped.set(gk,g); }
          g.damages.push(r.damage);
        }
        for(const g of grouped.values()) {
          g.damages.sort((a,b)=>b-a);
          const floorKey=`${round}:${g.seat}:${g.chess}`;
          const sumTop=g.damages.reduce((s,v)=>s+v,0);
          this.serverTopChessMax.set(floorKey,Math.max(this.serverTopChessMax.get(floorKey)??0,sumTop));
          const same=row.operators
            .filter(o=>o.seat===g.seat && o.chess===g.chess)
            .sort((a,b)=>b.reported-a.reported || b.ranking-a.ranking || a.key.localeCompare(b.key));
          if(same.length>=2 && g.damages.length===1) {
            // 已有 2+ 独立实体精确上报，单条榜单可能为同棋子汇总或单只上榜：不覆盖单只伤害，避免重复放大。
            continue;
          }
          for(let i=0;i<g.damages.length;i++) {
            const dmg=g.damages[i];
            let target=same[i];
            if(!target) {
              const slotKey=i===0 && !row.operators.some(o=>o.key===`${g.seat}:${g.chess}`)
                ? `${g.seat}:${g.chess}`
                : `${g.seat}:${g.chess}#top${i}`;
              target=this.createOperator(g.seat,g.chess,null,slotKey,'');
              row.operators.push(target);
              same.push(target);
            }
            target.ranking=Math.max(target.ranking,dmg);
            target.damage=Math.max(target.reported,target.ranking);
          }
        }
        changed=true;
      }
    }
    if(changed) this.recalculate(row);
    return changed;
  }

  private recalculate(row:DamageRound):void {
    for(const player of row.players) {
      if(player.source==='settlement') continue;
      const ops=row.operators.filter(o=>o.seat===player.seat);
      const observed=this.observed.get(row.round)?.has(player.seat);
      const reportedSum=ops.reduce((n,o)=>n+o.reported,0);
      const rankingByChess=new Map<number,number>();
      for(const o of ops) {
        if(o.chess!=null) rankingByChess.set(o.chess,(rankingByChess.get(o.chess)??0)+o.ranking);
      }
      let rankingFloor=ops.reduce((n,o)=>n+(o.chess==null?o.ranking:0),0);
      for(const [chess,sum] of rankingByChess) {
        const topMax=this.serverTopChessMax.get(`${row.round}:${player.seat}:${chess}`)??0;
        rankingFloor+=Math.max(sum,topMax);
      }
      const baseDamage=Math.max(reportedSum,rankingFloor);
      const milestoneFloor=player.milestoneRatio && row.bossMaxHp ? Math.round(row.bossMaxHp * player.milestoneRatio) : 0;
      if(milestoneFloor > baseDamage) {
        player.damage=milestoneFloor;
        player.source='milestone';
      } else if(ops.length || observed) {
        // 无阵容时的未知实体与后续榜单可能指向同一干员，不能把两者相加。
        player.damage=baseDamage;
        player.source=observed?'reported':'ranking';
      } else if(player.milestoneRatio) {
        player.damage=milestoneFloor > 0 ? milestoneFloor : null;
        player.source='milestone';
      } else {
        player.damage=null;
        player.source='pending';
      }
    }
    row.operators.sort((a,b)=>b.damage-a.damage || a.key.localeCompare(b.key));
  }

  settle(p:Buffer):void {
    if(p.length<13 || p[0]!==0 || ![7,8].includes(p[1]))return;
    const row=this.rounds.find(r=>r.round===p[2]), n=p.readUInt16BE(11);
    if(n!==4 || p.length<13+14*n)return;
    const totals: Array<{seat:number;damage:number}>=[];
    for(let i=0;i<n;i++) {
      const off=13+14*i,seat=p[off],damage=p.readUInt32BE(off+10);
      if(seat<1||seat>4||totals.some(t=>t.seat===seat))return;
      totals.push({seat,damage});
    }
    if(row) {
      for(const t of totals)Object.assign(row.players.find(p=>p.seat===t.seat)!,{damage:t.damage,source:'settlement'});
    }
    // 终局 settle 尾部携带 boss_records：7 个空列表(14B) + last_hp_cost(u16 + 3*k) + boss_records。
    let off = 13 + 14 * n;
    if (off + 16 > p.length) return;
    for (let i = 0; i < 14; i++) if (p[off + i] !== 0) return;
    off += 14;
    const hpCostCount = p.readUInt16BE(off); off += 2;
    if (hpCostCount > 16 || off + hpCostCount * 3 + 2 > p.length) return;
    off += hpCostCount * 3;
    const outer = p.readUInt16BE(off); off += 2;
    if (outer > 4) return;
    for (let i = 0; i < outer; i++) {
      if (off + 3 > p.length) return;
      off += 1; // group/flag
      const inner = p.readUInt16BE(off); off += 2;
      if (inner > 8) return;
      for (let j = 0; j < inner; j++) {
        if (off + 2 > p.length) return;
        const len = p.readUInt16BE(off); off += 2;
        if (len > 64 || off + len + 2 > p.length) return;
        off += len;
        const defeated = p[off++] !== 0;
        const isHidden = p[off++] !== 0;
        const target = this.rounds.find(r => r.round === (isHidden ? 15 : 14));
        if (target) target.defeated = defeated;
      }
    }
  }
}
