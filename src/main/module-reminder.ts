import type { LiveEngine } from '../engine/engine';

export interface ModuleReminder {
  stage: 'opening' | 'settlement';
  names: string[];
  expiresAt: number;
}

// 只检查已识别的本人编队。空装备可能是尚无模组，001 才是基础证章。
function missingModules(engine: LiveEngine, charNames: ReadonlyMap<string, string>): string[] {
  const seat = engine.current.mySeat;
  if (seat == null) return [];
  const names = new Set<string>();
  for (const { charId, currentEquip, charType } of engine.getPlayerLoadouts(seat)) {
    if (charType !== 0 && charType !== 3) continue;
    if (charId === 'char_237_gravel' || !currentEquip.startsWith('uniequip_001_')) continue;
    const name = charNames.get(charId);
    if (name) names.add(name);
  }
  return [...names];
}

// 生命周期跟随整局，结算后即使实时引擎已清空也保留提示至到期。
export class ModuleReminderTracker {
  private opened = false;
  private settled = false;
  private notice?: ModuleReminder;

  update(engine: LiveEngine, charNames: ReadonlyMap<string, string>, now = Date.now()): void {
    if (this.opened || this.settled) return;
    const { round, phase, decision } = engine.current;
    if (round !== 1 || phase !== 'prep' || decision?.round === round) return;
    const names = missingModules(engine, charNames);
    if (!names.length) return;
    this.opened = true;
    this.notice = { stage: 'opening', names, expiresAt: now + 10_000 };
  }

  settle(engine: LiveEngine, charNames: ReadonlyMap<string, string>, now = Date.now()): void {
    if (this.settled) return;
    this.settled = true;
    const names = missingModules(engine, charNames);
    this.notice = names.length ? { stage: 'settlement', names, expiresAt: now + 15_000 } : undefined;
  }

  current(now = Date.now()): ModuleReminder | undefined {
    return this.notice && now < this.notice.expiresAt ? this.notice : undefined;
  }
}
