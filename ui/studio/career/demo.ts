import { sum, type Match, type Round, type Unit } from './model.ts';

// Fixed synthetic examples. These have no file paths and never enter the local index.
const roster = [
  ['逻各斯', 'char_4133_logos'],
  ['艾雅法拉', 'char_180_amgoat'],
  ['薇薇安娜', 'char_4098_vvana'],
  ['霍尔海雅', 'char_4027_heyak'],
  ['空弦', 'char_332_archet'],
  ['佩佩', 'char_4058_pepe'],
  ['帕拉斯', 'char_485_pallas'],
  ['纯烬艾雅法拉', 'char_1016_agoat2'],
  ['能天使', 'char_103_angel'],
  ['银灰', 'char_172_svrash'],
  ['伊芙利特', 'char_134_ifrit'],
  ['塞雷娅', 'char_202_demkni'],
];
const names = ['精准', '远见', '灵巧', '奥术', '谢拉格', '炎', '聚合'];
const ids = ['preciShip', 'visiShip', 'skillfulShip', 'arcaneShip', 'kjeragShip', 'yanShip', 'docShip'];
const points = [
  366, 167, 189, 731, 625, 878, 959, 388, 625, 679, 954, 863, 426, 503, 999, 984, 702, 512, 415, 842,
];

export const examples: Match[] = points
  .map<Match>((peak, i) => {
    const solo = i % 3 === 1,
      max = i === 17 ? 7 : i % 5 === 2 ? 11 : i % 4 === 1 ? 14 : 15;
    const result = max === 7 ? 'unknown' : max < 14 ? 'loss' : 'win';
    const bonds = [0, 1, 2, 3, 4].map((k) => {
      const j = (k + [0, 1, 3, 2, 0, 4, 5][i % 7]) % names.length;
      return { id: ids[j], name: names[j], stack: Math.round(peak * [1, 0.79, 0.58, 0.36, 0.19][k]) };
    });
    const strategy = ['复奏', '坚雷', '华法琳', '妮芙', '老鲤'][i % 5];
    const boss14 = max >= 14 ? 880000 + i * 26031 : null,
      boss15 = max === 15 ? 5420000 + i * 211250 : null;
    const unit = (j: number): Unit => {
      const [name, av] = roster[(j + i * 5 + 1) % roster.length];
      return {
        name,
        av,
        elite: j < 5,
        x: j % 4,
        y: Math.floor(j / 4),
        gear: j % 2 ? ['变形同构体'] : ['谢拉格不融冰', '变形同构体'],
      };
    };
    const rounds: Round[] = Array.from({ length: max }, (_, k) => {
      const n = k + 1,
        count = Math.min(8, 2 + Math.floor(n / 2)),
        leak = n < 14 && (n + i) % 4 === 0 ? ((n + i) % 9) + 1 : 0;
      const refresh = n % 4;
      return {
        number: n,
        board: Array.from({ length: count }, (_, j) => unit(j)),
        bench: [unit(count), unit(count + 1)],
        bonds: bonds
          .slice(0, Math.min(5, n))
          .map((b) => ({ ...b, stack: Math.round(b.stack * (n / max) ** 1.7) })),
        gold: 5 + n + (i % 4),
        hp: result === 'loss' && n === max ? 0 : 20 - k,
        tier: Math.min(6, 1 + Math.floor(n / 2)),
        leaks: n < 14 ? leak : null,
        cover: solo || n >= 14 ? null : !leak && n % 3 === 0 ? 3 + (n % 7) : 0,
        notes: [
          unit(count - 1).name + ' · 买入',
          '付费刷新 ×' + refresh,
          ...(n % 2 === 0 && n <= 10 ? ['升级商店'] : []),
        ],
        income: [Math.min(n + 3, 11), n % 6, 2, n % 4, 3, 1],
        expenses: [(n % 6) + 5, n % 4, refresh * 2, n % 2 === 0 && n <= 10 ? 4 : 0],
      };
    }).filter((r) => i !== 17 || r.number !== 6);
    const units = rounds
      .at(-1)!
      .board.map((u, j) => ({
        ...u,
        damage:
          max >= 14
            ? Math.floor((boss15 ?? boss14 ?? 0) * [0.42, 0.22, 0.15, 0.09, 0.07, 0.03, 0.02, 0][j])
            : undefined,
      }));
    const gap = i === 17;
    return {
      id: 'sample-' + i,
      missing: gap ? [6] : undefined,
      date: '2026-12-' + String(10 + Math.floor(i / 2)) + ' ' + (i % 2 ? '21:35' : '19:20'),
      mode: solo ? '单人' : '联机',
      difficulty: solo ? '规程等级 ' + (17 + (i % 3)) : '终极模拟',
      strategy,
      result,
      max,
      bonds,
      units,
      spent: gap ? undefined : sum(rounds.flatMap((r) => r.expenses!)),
      refresh: gap ? undefined : sum(rounds.map((r) => r.expenses![2] / 2)),
      leaks: gap ? undefined : sum(rounds.map((r) => r.leaks ?? 0)),
      cover: solo || gap ? undefined : sum(rounds.map((r) => r.cover ?? 0)),
      boss14,
      boss15,
      demoTeam: solo || max < 14 ? undefined : Math.round((boss15 ?? boss14 ?? 0) / (0.24 + (i % 5) * 0.09)),
      demo: rounds,
    };
  })
  .reverse();
