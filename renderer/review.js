/* 冷峻方舟风 · 10 页流派攻略工作台交互逻辑（零 AI 腔预填 + 顶部层数栏裁切 + Boss 播报特写 + 多局叠层筛选 + Ctrl+V 粘贴） */
(() => {
  const $ = (id) => document.getElementById(id);
  const R = window.ReviewRender;
  const ROLE_OPTIONS = ['核心输出', '精锐核心', '高费主力', '承伤阻挡', '功能辅助', '成型组件', '前期过渡'];
  const TIP_TAGS = ['避坑', '运营', '站位', '装备'];
  const TIER_C = ['#8c9094', '#8c9094', '#d6d9dd', '#27d6a0', '#22b0e3', '#f2c315', '#f27a12'];
  const PAGE_DEFS = [
    { key: 'cover', label: 'P1 封面', slideId: 'cover' },
    { key: 'proof', label: 'P2 战绩高光', slideId: 'proof' },
    { key: 'strategy', label: 'P3 思路升本', slideId: 'strategy' },
    { key: 'operators', label: 'P4 干员特质', slideId: 'operators' },
    { key: 'subBonds', label: 'P5 小盟约', slideId: 'subBonds' },
    { key: 'early', label: 'P6 道中前期', slideId: 'stage-early' },
    { key: 'mid', label: 'P7 道中中期', slideId: 'stage-mid' },
    { key: 'late', label: 'P8 道中后期', slideId: 'stage-late' },
    { key: 'boss', label: 'P9 Boss播报', slideId: 'boss' },
    { key: 'tips', label: 'P10 注意要点', slideId: 'tips' },
  ];
  const EXCLUDED_SUB_BONDS = new Set(['suntShip', 'soloShip', 'maniShip', 'emptyShip']);

  let selectedFile = '';
  let loadGeneration = 0;
  let mediaRequest = 0;
  let review = null;
  let draft = null;
  let routeData = null;
  let videoMeta = null;
  let historyStats = null;
  let sklandStatus = null;
  const terrainCache = new Map();
  const mediaCache = new Map();
  const frameUrlMemo = new Map();
  const slotReqSeq = new Map();
  let slides = [];
  let activeSlideId = 'cover';
  let rightTab = 'slides';
  let copyMode = 'xhs';
  let mdCustom = false;
  let xhsCustom = false;
  let saveTimer = null;
  let lastExportDir = '';

  function canUseVideo() {
    return Boolean(review?.meta?.videoFile && videoMeta?.available && videoMeta?.ffmpegReady);
  }

  function defaultRoundAbsMs(rev, rd, anchor = 'default') {
    if (!rd) return rev.meta.t0;
    const t0 = rev.meta.t0;
    const start = t0 + rd.startMs;
    const battle = rd.battleStartMs != null ? t0 + rd.battleStartMs : start + Math.round((rd.endMs - rd.startMs) * 0.45);
    const end = t0 + rd.endMs;
    const mid = Math.round((battle + end) / 2);
    if (anchor === 'prep') return Math.max(start, battle - 2000);
    if (anchor === 'start3') return Math.min(end, battle + 3000);
    if (anchor === 'battle10') return Math.min(end, battle + 10000);
    if (anchor === 'battle22') return Math.min(end, battle + 22000);
    if (anchor === 'mid') return mid;
    if (anchor === 'late') return Math.max(battle, end - 8000);
    return rd.isBoss ? Math.max(battle, end - 8000) : Math.min(end, battle + 6000);
  }

  function clampVideoAbsMs(rev, absMs) {
    const lo = videoMeta?.firstAt ?? rev.meta.t0;
    const hi = videoMeta?.lastAt ?? (rev.meta.t0 + rev.meta.durationMs);
    return Math.round(Math.max(lo, Math.min(hi, absMs)));
  }

  function defaultTitle(rev) {
    const strat = rev.strategy?.band || '';
    const skill = rev.strategy?.name && rev.strategy.name !== strat ? rev.strategy.name : '';
    const topSeries = rev.bondSeries?.[0];
    const mainName = topSeries?.name || rev.finalBonds.find((b) => b.active)?.name || rev.meta.modeName;
    const prefix = strat ? `${strat}${skill ? ` · ${skill}` : ' · 实战攻略'}` : `${rev.meta.modeName} · 实战攻略`;
    if (topSeries && topSeries.peak >= 80) {
      return `${prefix} | **${topSeries.peak}层 ${mainName}**`;
    }
    return `${prefix} | **${mainName}流派**`;
  }

  function defaultCoverBadge(rev) {
    const top = rev.bondSeries?.[0];
    if (top && top.peak > 0) return `${top.peak}层 ${top.name}`;
    if (!rev.meta.cleared) return `R${rev.meta.maxRound}`;
    return rev.meta.secretFailed ? `R${Math.max(1, rev.meta.maxRound - 1)} 通关` : `R${rev.meta.maxRound} 通关`;
  }

  function defaultSubBonds(rev) {
    const mainId = rev.bondSeries?.[0]?.id || rev.finalBonds.find((b) => b.active)?.id || '';
    const catalog = rev.covenantCatalog || [];
    const activeStrong = catalog.filter(
      (c) => c.id !== mainId && c.activeInMatch && !EXCLUDED_SUB_BONDS.has(c.id) && (!c.stack || c.peakStackInMatch >= 10),
    );
    const activeWeak = catalog.filter(
      (c) => c.id !== mainId && c.activeInMatch && !EXCLUDED_SUB_BONDS.has(c.id) && c.stack && c.peakStackInMatch < 10,
    );
    const pool = activeStrong.length >= 3
      ? activeStrong.slice(0, 4)
      : [
          ...activeStrong,
          ...activeWeak,
          ...catalog.filter((c) => c.id !== mainId && !c.activeInMatch && !c.isFaction && !EXCLUDED_SUB_BONDS.has(c.id)),
        ].slice(0, 4);
    return pool.map((c) => {
      const playedOps = c.members.filter((m) => m.played).slice(0, 4).map((m) => m.name);
      const ops = playedOps.length >= 2
        ? playedOps
        : [...new Set([...playedOps, ...c.members.slice(0, 3).map((m) => m.name)])].slice(0, 4);
      return { id: c.id, enabled: true, ops, note: '' };
    });
  }

  function buildDefaultDraft(rev) {
    const vidOk = Boolean(rev.meta.videoFile && videoMeta?.available && videoMeta?.ffmpegReady);
    const bossNo = rev.bossFocusRound ?? rev.rounds.filter((r) => r.isBoss).at(-1)?.round ?? rev.rounds.at(-1)?.round ?? null;
    const bossRd = rev.rounds.find((r) => r.round === bossNo) || rev.rounds.at(-1);
    const r14 = rev.rounds.find((r) => r.round === 14);
    const lateNo = rev.suggestedStages?.late ?? rev.rounds.filter((r) => !r.isBoss).at(-1)?.round ?? null;
    const lateRd = rev.rounds.find((r) => r.round === lateNo) || rev.rounds.at(-1);

    const opGroups = [
      { id: 'grp-1', title: '战力核心', mode: 'individual' },
      { id: 'grp-2', title: '叠层与运营组件', mode: 'cluster' },
    ];
    const operators = {};
    rev.operators.forEach((op, idx) => {
      operators[op.name] = {
        checked: op.inFinalBoard && idx < 6,
        groupId: R.CARRY_ROLES.has(op.suggestedRole) ? 'grp-1' : 'grp-2',
        order: idx,
        elite: Boolean(op.elite),
        equips: [...(op.equips || [])],
        role: op.suggestedRole || '成型组件',
        traitMode: op.elite ? 'elite' : 'normal',
        traitText: '',
        note: '',
      };
    });

    const rounds = {};
    for (const rd of rev.rounds) {
      rounds[rd.round] = {
        note: '',
        fullBoss: Boolean(rd.isBoss),
        eventIds: [], // 默认不塞抓包原始日志，仅在用户主动点选时加入
        visual: {
          mode: vidOk ? 'video' : 'board',
          absMs: vidOk ? clampVideoAbsMs(rev, defaultRoundAbsMs(rev, rd, 'battle10')) : null,
          crop: 'battle',
          imagePath: '',
        },
      };
    }

    // P2 顶部：仅截取上方盟约层数栏横条（默认 R15 与 R14 两条）
    const proofShots = [
      {
        id: 'proof0',
        enabled: true,
        label: bossRd ? `R${bossRd.round}` : '高光',
        mode: vidOk ? 'video' : 'image',
        absMs: vidOk && bossRd ? clampVideoAbsMs(rev, defaultRoundAbsMs(rev, bossRd, 'late')) : null,
        crop: 'bond-strip',
        imagePath: '',
      },
      {
        id: 'proof1',
        enabled: Boolean(r14),
        label: r14 ? 'R14' : (lateRd ? `R${lateRd.round}` : '局2'),
        mode: vidOk ? 'video' : 'image',
        absMs: vidOk ? clampVideoAbsMs(rev, defaultRoundAbsMs(rev, r14 || lateRd, 'late')) : null,
        crop: 'bond-strip',
        imagePath: '',
      },
      {
        id: 'proof2',
        enabled: false,
        label: lateRd ? `R${lateRd.round}` : '局3',
        mode: vidOk ? 'video' : 'image',
        absMs: vidOk && lateRd ? clampVideoAbsMs(rev, defaultRoundAbsMs(rev, lateRd, 'battle10')) : null,
        crop: 'bond-strip',
        imagePath: '',
      },
    ];

    const hasBoss = rev.damage.length > 0 || rev.rounds.some((r) => r.isBoss);
    return {
      schema: 3,
      themeKey: 'auto',
      compactMerge: true,
      headings: {},
      pages: {
        cover: true,
        proof: true,
        strategy: true,
        operators: true,
        subBonds: true,
        early: rev.suggestedStages?.early != null,
        mid: rev.suggestedStages?.mid != null,
        late: rev.suggestedStages?.late != null,
        boss: hasBoss,
        tips: true,
      },
      showRoutes: true,
      showOfficialStrategyDesc: true,
      showOfficialTraits: true,
      showBondDesc: true,
      title: defaultTitle(rev),
      subtitle: '',
      coverBadge: defaultCoverBadge(rev),
      coverFocus: 'orbs',
      coverVisual: {
        mode: vidOk ? 'video' : 'board',
        absMs: vidOk && bossRd ? clampVideoAbsMs(rev, defaultRoundAbsMs(rev, bossRd, 'late')) : null,
        crop: 'battle',
        imagePath: '',
      },
      proof: {
        shots: proofShots,
        recordSource: 'image', // 默认优先官方战绩截图，无 KPI 指标卡
        recordImagePath: '',
        curveSource: 'chart',
        curveImagePath: '',
        chartDataSource: 'auto',
        chartFilter: 'bond',
        hiddenMatchIds: [],
        note: '',
      },
      strategyNote: '',
      upgradeSteps: (rev.upgradeSteps || []).map((u) => ({ round: u.round, term: u.term, note: '' })),
      opGroups,
      extraOperators: [],
      operators,
      subBonds: defaultSubBonds(rev),
      subBondNote: '',
      stages: {
        early: { round: rev.suggestedStages?.early ?? null, note: '' },
        mid: { round: rev.suggestedStages?.mid ?? null, note: '' },
        late: { round: rev.suggestedStages?.late ?? null, note: '' },
      },
      extraRounds: [],
      rounds,
      bossRound: bossNo,
      bossVisual: {
        mode: vidOk ? 'video' : 'board',
        absMs: vidOk && bossRd ? clampVideoAbsMs(rev, defaultRoundAbsMs(rev, bossRd, 'late')) : null,
        crop: 'battle',
        imagePath: '',
      },
      bossBroadcastVisual: {
        mode: 'same', // 'same' | 'video' | 'image'
        absMs: vidOk && bossRd ? clampVideoAbsMs(rev, defaultRoundAbsMs(rev, bossRd, 'late')) : null,
        imagePath: '',
      },
      bossNote: '',
      tips: [], // 默认零 AI 套话预填：由用户自行添加，没写时自动不生成注意要点页
      closingCta: '',
      customMarkdown: '',
      customXhsText: '',
    };
  }

  function mergeVisual(base, saved) {
    if (!saved || typeof saved !== 'object') return { ...base };
    const mode = saved.mode === 'video' || saved.mode === 'image' || saved.mode === 'board' ? saved.mode : base.mode;
    const crop = saved.crop === 'full' ? 'full' : 'battle';
    const absMs = typeof saved.absMs === 'number' && Number.isFinite(saved.absMs) ? saved.absMs : base.absMs;
    const imagePath = typeof saved.imagePath === 'string' ? saved.imagePath : base.imagePath;
    return { mode, absMs, crop, imagePath };
  }

  function mergeDraft(base, saved) {
    if (!saved || typeof saved !== 'object') return base;
    // 旧版 v1/v2 草稿平滑升级到 v3
    if (saved.schema !== 3) {
      const m = {
        ...base,
        title: typeof saved.title === 'string' ? saved.title : base.title,
        subtitle: typeof saved.subtitle === 'string' ? saved.subtitle : base.subtitle,
        strategyNote: typeof saved.strategyNote === 'string' ? saved.strategyNote : (typeof saved.buildNote === 'string' ? saved.buildNote : ''),
        bossNote: typeof saved.bossNote === 'string' ? saved.bossNote : (typeof saved.closingNote === 'string' ? saved.closingNote : ''),
        showRoutes: typeof saved.showRoutes === 'boolean' ? saved.showRoutes : base.showRoutes,
        coverVisual: mergeVisual(base.coverVisual, saved.coverVisual),
        bossVisual: mergeVisual(base.bossVisual, saved.bossVisual),
        customMarkdown: typeof saved.customMarkdown === 'string' ? saved.customMarkdown : '',
        customXhsText: typeof saved.customXhsText === 'string' ? saved.customXhsText : '',
      };
      if (saved.proof?.recordImagePath) { m.proof.recordImagePath = saved.proof.recordImagePath; m.proof.recordSource = 'image'; }
      if (saved.proof?.curveImagePath) { m.proof.curveImagePath = saved.proof.curveImagePath; }
      if (saved.operators && typeof saved.operators === 'object') {
        for (const [k, v] of Object.entries(saved.operators)) {
          if (m.operators[k] && v && typeof v === 'object') m.operators[k] = { ...m.operators[k], ...v };
        }
      }
      return m;
    }

    const savedHeadings = (saved.headings && typeof saved.headings === 'object') ? { ...saved.headings } : {};
    const mergedOpGroups = Array.isArray(saved.opGroups) && saved.opGroups.length > 0
      ? saved.opGroups.map((g, i) => ({
          id: String(g?.id || `grp-${i + 1}`),
          title: typeof g?.title === 'string' ? g.title : '',
          mode: g?.mode === 'cluster' ? 'cluster' : 'individual',
        }))
      : [
          {
            id: 'grp-1',
            title: typeof savedHeadings.operatorsCarry === 'string' ? savedHeadings.operatorsCarry : base.opGroups[0].title,
            mode: 'individual',
          },
          {
            id: 'grp-2',
            title: typeof savedHeadings.operatorsSupport === 'string' ? savedHeadings.operatorsSupport : base.opGroups[1].title,
            mode: 'cluster',
          },
        ];

    const merged = {
      ...base,
      themeKey: typeof saved.themeKey === 'string' ? saved.themeKey : base.themeKey,
      compactMerge: typeof saved.compactMerge === 'boolean' ? saved.compactMerge : base.compactMerge,
      headings: savedHeadings,
      pages: { ...base.pages, ...(saved.pages || {}) },
      showRoutes: typeof saved.showRoutes === 'boolean' ? saved.showRoutes : base.showRoutes,
      showOfficialStrategyDesc: typeof saved.showOfficialStrategyDesc === 'boolean' ? saved.showOfficialStrategyDesc : base.showOfficialStrategyDesc,
      showOfficialTraits: typeof saved.showOfficialTraits === 'boolean' ? saved.showOfficialTraits : base.showOfficialTraits,
      showBondDesc: typeof saved.showBondDesc === 'boolean' ? saved.showBondDesc : base.showBondDesc,
      title: typeof saved.title === 'string' ? saved.title : base.title,
      subtitle: typeof saved.subtitle === 'string' ? saved.subtitle : base.subtitle,
      coverBadge: typeof saved.coverBadge === 'string' ? saved.coverBadge : base.coverBadge,
      coverFocus: saved.coverFocus === 'strip' || saved.coverFocus === 'none' || saved.coverFocus === 'orbs' ? saved.coverFocus : base.coverFocus,
      coverVisual: mergeVisual(base.coverVisual, saved.coverVisual),
      proof: {
        ...base.proof,
        ...(saved.proof || {}),
        shots: Array.isArray(saved.proof?.shots)
          ? base.proof.shots.map((bs, i) => ({ ...bs, ...(saved.proof.shots[i] || {}), id: bs.id }))
          : base.proof.shots,
        hiddenMatchIds: Array.isArray(saved.proof?.hiddenMatchIds) ? saved.proof.hiddenMatchIds : [],
      },
      strategyNote: typeof saved.strategyNote === 'string' ? saved.strategyNote : base.strategyNote,
      upgradeSteps: Array.isArray(saved.upgradeSteps) ? saved.upgradeSteps : base.upgradeSteps,
      opGroups: mergedOpGroups,
      extraOperators: Array.isArray(saved.extraOperators)
        ? saved.extraOperators.filter((x) => typeof x === 'string' && x.trim())
        : [],
      subBonds: Array.isArray(saved.subBonds) ? saved.subBonds : base.subBonds,
      subBondNote: typeof saved.subBondNote === 'string' ? saved.subBondNote : base.subBondNote,
      stages: {
        early: { ...base.stages.early, ...(saved.stages?.early || {}) },
        mid: { ...base.stages.mid, ...(saved.stages?.mid || {}) },
        late: { ...base.stages.late, ...(saved.stages?.late || {}) },
      },
      extraRounds: Array.isArray(saved.extraRounds) ? saved.extraRounds.map(Number).filter(Number.isFinite) : [],
      bossRound: typeof saved.bossRound === 'number' ? saved.bossRound : base.bossRound,
      bossVisual: mergeVisual(base.bossVisual, saved.bossVisual),
      bossBroadcastVisual: { ...base.bossBroadcastVisual, ...(saved.bossBroadcastVisual || {}) },
      bossNote: typeof saved.bossNote === 'string' ? saved.bossNote : base.bossNote,
      tips: Array.isArray(saved.tips) ? saved.tips : base.tips,
      closingCta: typeof saved.closingCta === 'string' ? saved.closingCta : base.closingCta,
      customMarkdown: typeof saved.customMarkdown === 'string' ? saved.customMarkdown : '',
      customXhsText: typeof saved.customXhsText === 'string' ? saved.customXhsText : '',
      operators: { ...base.operators },
      rounds: { ...base.rounds },
    };
    const validGrpIds = new Set(merged.opGroups.map((g) => g.id));
    if (saved.operators && typeof saved.operators === 'object') {
      let extraIdx = Object.keys(base.operators).length;
      for (const [k, v] of Object.entries(saved.operators)) {
        if (!v || typeof v !== 'object') continue;
        const b = merged.operators[k] || {
          checked: Boolean(v.checked),
          groupId: merged.opGroups[0]?.id || 'grp-1',
          order: extraIdx++,
          elite: true,
          equips: [],
          role: '成型组件',
          traitMode: 'elite',
          traitText: '',
          note: '',
        };
        const legacyGrp = R.CARRY_ROLES.has(v.role || b.role) ? (merged.opGroups[0]?.id || 'grp-1') : (merged.opGroups[1]?.id || merged.opGroups[0]?.id || 'grp-1');
        merged.operators[k] = {
          ...b,
          ...v,
          groupId: v.groupId && validGrpIds.has(v.groupId) ? v.groupId : (validGrpIds.has(b.groupId) ? b.groupId : legacyGrp),
          order: typeof v.order === 'number' && Number.isFinite(v.order) ? v.order : b.order,
          elite: typeof v.elite === 'boolean' ? v.elite : b.elite,
          equips: Array.isArray(v.equips) ? v.equips.filter(Boolean) : b.equips,
        };
      }
    }
    if (saved.rounds && typeof saved.rounds === 'object') {
      for (const [k, v] of Object.entries(saved.rounds)) {
        const rn = Number(k);
        if (merged.rounds[rn] && v && typeof v === 'object') {
          merged.rounds[rn] = {
            ...merged.rounds[rn],
            note: typeof v.note === 'string' ? v.note : merged.rounds[rn].note,
            fullBoss: typeof v.fullBoss === 'boolean' ? v.fullBoss : merged.rounds[rn].fullBoss,
            eventIds: Array.isArray(v.eventIds) ? v.eventIds : merged.rounds[rn].eventIds,
            visual: mergeVisual(merged.rounds[rn].visual, v.visual),
          };
        }
      }
    }
    return merged;
  }

  async function flushSave() {
    if (!saveTimer) return;
    clearTimeout(saveTimer);
    saveTimer = null;
    const editing = draft;
    try {
      await window.reviewApi.saveDraft(review.meta.name, editing);
      if (draft === editing && !saveTimer) $('save-status').textContent = '草稿已自动保存';
    } catch {
      if (draft === editing) $('save-status').textContent = '草稿保存失败';
    }
  }

  function scheduleSave() {
    if (!review || !draft) return;
    $('save-status').textContent = '保存中…';
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(flushSave, 350);
  }

  window.addEventListener('pagehide', flushSave);

  async function preloadTerrains(mapId) {
    if (!mapId || !/^act3autochess_m\d{2}$/.test(mapId)) return;
    await Promise.all(['initial', 'boss'].map(async (stage) => {
      const key = `${mapId}:${stage}`;
      if (terrainCache.has(key)) return;
      try {
        const bundle = await window.reviewApi.terrainMap(mapId, stage);
        if (!bundle || bundle.levelId !== mapId) return;
        const assetBase = (typeof window.reviewApi?.assetsBase === 'string' && window.reviewApi.assetsBase)
          || (typeof window.api?.assetsBase === 'string' && window.api.assetsBase)
          || '../assets';
        const url = `${assetBase}/maps/tunlab/maps/${mapId.slice('act3autochess_'.length)}-${stage}.webp`;
        const img = new Image();
        img.src = url;
        await img.decode();
        const imgRatio = img.naturalHeight > 0 ? img.naturalWidth / img.naturalHeight : 0;
        const bundleRatio = bundle.image.h > 0 ? bundle.image.w / bundle.image.h : 0;
        if (img.naturalWidth > 0 && bundleRatio > 0 && Math.abs(imgRatio - bundleRatio) / bundleRatio <= 0.02) {
          terrainCache.set(key, { bundle, url });
        }
      } catch { /* fallback */ }
    }));
  }

  function fitPreviewScale() {
    const stage = $('pv-stage');
    const frame = $('pv-frame');
    const scaler = $('pv-scaler');
    if (!stage || !frame || !scaler) return;
    const availW = Math.max(120, stage.clientWidth - 12);
    const availH = Math.max(160, stage.clientHeight - 12);
    const scale = Math.min(availW / 540, availH / 720, 1);
    frame.style.width = `${Math.floor(540 * scale)}px`;
    frame.style.height = `${Math.floor(720 * scale)}px`;
    scaler.style.transform = `scale(${scale})`;
  }
  new ResizeObserver(fitPreviewScale).observe($('pv-stage'));

  function resolveSlideId(targetId) {
    if (slides.some((s) => s.id === targetId)) return targetId;
    const viaAlias = slides.find((s) => Array.isArray(s.aliases) && s.aliases.includes(targetId));
    if (viaAlias) return viaAlias.id;
    return slides[0]?.id || '';
  }

  function jumpToSlide(slideId) {
    rightTab = 'slides';
    syncRightTab();
    activeSlideId = slideId;
    refreshPreview();
  }

  function defaultHeadingForKey(key) {
    if (!review || !draft) return R.HEADING_DEFAULTS[key] || '';
    if (key === 'proofRecord') {
      const hasImg = draft.proof?.recordSource === 'image' && Boolean(mediaCache.get('proofRecordImg')?.url || draft.proof?.recordImagePath);
      return hasImg ? R.HEADING_DEFAULTS.proofRecordImg : R.HEADING_DEFAULTS.proofRecord;
    }
    if (key === 'proofChart') {
      return draft.proof?.curveSource === 'image' ? R.HEADING_DEFAULTS.proofChartImg : R.HEADING_DEFAULTS.proofChart;
    }
    if (key === 'bossMain') {
      const bNo = draft.bossRound ?? review.bossFocusRound ?? 15;
      return `R${bNo} Boss 实机与伤害播报`;
    }
    if (key === 'bossRank') {
      const bNo = draft.bossRound ?? review.bossFocusRound;
      const dmg = bNo != null ? review.damage.find((d) => d.round === bNo) : review.damage.at(-1);
      if (!dmg) return '输出统计';
      const mySeat = review.meta.mySeat;
      const sorted = [...(dmg.players || [])].filter((p) => p.damage != null).sort((a, b) => (b.damage || 0) - (a.damage || 0));
      const total = sorted.reduce((s, p) => s + (p.damage || 0), 0);
      const myIdx = sorted.findIndex((p) => p.seat === mySeat);
      const myP = sorted[myIdx];
      const share = myP && total > 0 ? ((myP.damage / total) * 100).toFixed(1) : null;
      return myP ? `我方 #${myIdx + 1} · ${R.fmtDmg(myP.damage)}${share ? `（${share}%）` : ''}` : `R${dmg.round} 输出统计`;
    }
    if (key.startsWith('roundTitle_')) {
      const rNo = Number(key.slice('roundTitle_'.length));
      const rd = review.rounds.find((r) => r.round === rNo);
      return `道中实机 · R${rNo}${rd?.summary?.term ? `（${rd.summary.term}本）` : ''}`;
    }
    return R.HEADING_DEFAULTS[key] || '';
  }

  function syncHeadingInputs() {
    if (!draft) return;
    if (!draft.headings) draft.headings = {};
    for (const inp of document.querySelectorAll('[data-hinput]')) {
      const key = inp.dataset.hinput;
      const def = defaultHeadingForKey(key);
      const cur = typeof draft.headings[key] === 'string' ? draft.headings[key] : def;
      if (document.activeElement !== inp) inp.value = cur;
      inp.placeholder = def ? `清空隐藏（原：${def}）` : '清空可隐藏子标题';
    }
  }

  function bindPreviewInlineHeadings() {
    const scaler = $('pv-scaler');
    if (!scaler || !draft) return;
    if (!draft.headings) draft.headings = {};

    for (const el of scaler.querySelectorAll('[data-hkey]')) {
      const key = el.dataset.hkey;
      el.title = '点击直接修改子标题（Enter 确认，清空则隐藏）';
      el.onclick = (e) => {
        e.stopPropagation();
        if (el.isContentEditable) return;
        const rawVal = typeof draft.headings[key] === 'string' ? draft.headings[key] : (el.textContent || '');
        el.textContent = rawVal;
        el.contentEditable = 'true';
        el.focus();
        const sel = window.getSelection();
        if (sel) sel.selectAllChildren(el);
      };
      el.oninput = () => {
        const next = (el.textContent || '').replace(/\r?\n+/g, ' ').trim();
        const def = defaultHeadingForKey(key);
        if (next === def) delete draft.headings[key];
        else draft.headings[key] = next;
        syncHeadingInputs();
        scheduleSave();
      };
      el.onkeydown = (e) => {
        if (e.key === 'Enter') { e.preventDefault(); el.blur(); }
        else if (e.key === 'Escape') { e.preventDefault(); el.dataset.cancelEdit = '1'; el.blur(); }
      };
      el.onblur = () => {
        el.contentEditable = 'false';
        if (el.dataset.cancelEdit === '1') { delete el.dataset.cancelEdit; refreshPreview(); return; }
        const next = (el.textContent || '').replace(/\r?\n+/g, ' ').trim();
        const def = defaultHeadingForKey(key);
        if (next === def) delete draft.headings[key];
        else draft.headings[key] = next;
        syncHeadingInputs();
        scheduleSave();
        refreshPreview();
      };
    }

    for (const el of scaler.querySelectorAll('[data-tip-idx]')) {
      const idx = Number(el.dataset.tipIdx);
      el.title = '点击直接修改该条要点的子标题';
      el.onclick = (e) => {
        e.stopPropagation();
        if (el.isContentEditable || !draft.tips?.[idx]) return;
        el.textContent = draft.tips[idx].tag || '';
        el.contentEditable = 'true';
        el.focus();
      };
      el.oninput = () => {
        if (!draft.tips?.[idx]) return;
        draft.tips[idx].tag = (el.textContent || '').replace(/\r?\n+/g, ' ').trim();
        renderP10Tips();
        scheduleSave();
      };
      el.onkeydown = (e) => {
        if (e.key === 'Enter') { e.preventDefault(); el.blur(); }
      };
      el.onblur = () => {
        el.contentEditable = 'false';
        if (!draft.tips?.[idx]) return;
        draft.tips[idx].tag = (el.textContent || '').replace(/\r?\n+/g, ' ').trim();
        renderP10Tips();
        scheduleSave();
        refreshPreview();
      };
    }

    for (const el of scaler.querySelectorAll('[data-grp-id]')) {
      const gid = el.dataset.grpId;
      el.title = '点击直接修改该干员分组小标（Enter 确认，清空则隐藏）';
      el.onclick = (e) => {
        e.stopPropagation();
        const grp = (draft.opGroups || []).find((g) => g.id === gid);
        if (el.isContentEditable || !grp) return;
        el.textContent = grp.title || '';
        el.contentEditable = 'true';
        el.focus();
        const sel = window.getSelection();
        if (sel) sel.selectAllChildren(el);
      };
      el.oninput = () => {
        const grp = (draft.opGroups || []).find((g) => g.id === gid);
        if (!grp) return;
        grp.title = (el.textContent || '').replace(/\r?\n+/g, ' ').trim();
        renderP4Operators();
        scheduleSave();
      };
      el.onkeydown = (e) => {
        if (e.key === 'Enter') { e.preventDefault(); el.blur(); }
        else if (e.key === 'Escape') { e.preventDefault(); el.dataset.cancelEdit = '1'; el.blur(); }
      };
      el.onblur = () => {
        el.contentEditable = 'false';
        if (el.dataset.cancelEdit === '1') { delete el.dataset.cancelEdit; refreshPreview(); return; }
        const grp = (draft.opGroups || []).find((g) => g.id === gid);
        if (!grp) return;
        grp.title = (el.textContent || '').replace(/\r?\n+/g, ' ').trim();
        renderP4Operators();
        scheduleSave();
        refreshPreview();
      };
    }
  }

  function refreshPreview() {
    if (!review || !draft) return;
    slides = R.buildSlides(review, draft, terrainCache, routeData, mediaCache, { historyStats, sklandStatus });
    $('tab-slides').textContent = `套图预览 (${slides.length}张)`;
    $('btn-export').textContent = `⬇ 导出套图 (${slides.length}张)`;
    $('btn-export').disabled = slides.length === 0;
    $('btn-export-dir').disabled = slides.length === 0;

    activeSlideId = resolveSlideId(activeSlideId);

    const pills = $('pv-pills');
    pills.innerHTML = '';
    for (const sl of slides) {
      const b = document.createElement('button');
      b.className = 'pv-pill' + (sl.id === activeSlideId ? ' on' : '');
      b.textContent = sl.tabLabel;
      b.onclick = () => { activeSlideId = sl.id; refreshPreview(); };
      pills.appendChild(b);
    }

    const curIdx = slides.findIndex((s) => s.id === activeSlideId);
    const cur = curIdx >= 0 ? slides[curIdx] : null;
    $('pv-prev').disabled = curIdx <= 0;
    $('pv-next').disabled = curIdx < 0 || curIdx >= slides.length - 1;
    $('pv-scaler').innerHTML = cur
      ? cur.html
      : '<div style="width:540px;height:720px;display:grid;place-items:center;color:#6d7887;font-size:13px">请在顶部开启至少一个页面</div>';
    $('pv-caption').textContent = cur ? `第 ${cur.index} / ${slides.length} 页 · ${cur.filename}.png（点击图中子标题可直接改字）` : '暂无选中页面';
    $('pv-video-hint').textContent = canUseVideo() ? '已关联实录抽帧' : '支持粘贴或导入截图';

    bindPreviewInlineHeadings();
    syncHeadingInputs();
    syncCopyPane();
    fitPreviewScale();
  }

  function currentMarkdownText() {
    if (!review || !draft) return '';
    return mdCustom && draft.customMarkdown ? draft.customMarkdown : R.buildMarkdown(review, draft);
  }

  function currentXhsText() {
    if (!review || !draft) return '';
    return xhsCustom && draft.customXhsText ? draft.customXhsText : R.buildXiaohongshuText(review, draft);
  }

  function syncCopyPane() {
    if (!review || !draft) return;
    for (const b of $('copy-mode-tabs').children) b.classList.toggle('on', b.dataset.mode === copyMode);
    const hint = $('copy-mode-hint');
    const editor = $('md-editor');
    const preview = $('md-preview');
    if (copyMode === 'xhs') {
      hint.textContent = '小红书官方不支持 Markdown，已转为纯文本排版（导出同时生成 小红书文案.txt 与 攻略文案.md）';
      editor.hidden = false; preview.hidden = true;
      editor.value = currentXhsText();
    } else if (copyMode === 'md-src') {
      hint.textContent = 'Markdown 源码（适合 B 站专栏与笔记文档）';
      editor.hidden = false; preview.hidden = true;
      editor.value = currentMarkdownText();
    } else {
      hint.textContent = 'Markdown 渲染预览';
      editor.hidden = true; preview.hidden = false;
      preview.innerHTML = R.renderMarkdownPreviewHTML(currentMarkdownText());
    }
  }

  async function hydrateSlotMedia(slotId, visual, onDone) {
    if (!review || !visual || visual.mode === 'board' || visual.mode === 'same') {
      mediaCache.delete(slotId);
      onDone?.();
      refreshPreview();
      return;
    }
    const seq = ++mediaRequest;
    slotReqSeq.set(slotId, seq);

    if (visual.mode === 'image') {
      if (!visual.imagePath) {
        mediaCache.set(slotId, { url: '', loading: false, error: '' });
        onDone?.();
        refreshPreview();
        return;
      }
      try {
        const url = await window.reviewApi.imageFileUrl(visual.imagePath);
        if (slotReqSeq.get(slotId) !== seq) return;
        mediaCache.set(slotId, url ? { url, loading: false } : { url: '', error: '找不到图片文件' });
      } catch (e) {
        if (slotReqSeq.get(slotId) !== seq) return;
        mediaCache.set(slotId, { url: '', error: e?.message || String(e) });
      }
      onDone?.();
      refreshPreview();
      return;
    }

    if (!canUseVideo()) {
      mediaCache.set(slotId, { url: '', error: '无同期录像或未安装 ffmpeg' });
      onDone?.();
      refreshPreview();
      return;
    }
    const absMs = clampVideoAbsMs(review, visual.absMs ?? review.meta.t0);
    visual.absMs = absMs;
    const cacheKey = `${review.meta.videoFile}|${absMs}`;
    if (frameUrlMemo.has(cacheKey)) {
      const hit = frameUrlMemo.get(cacheKey);
      mediaCache.set(slotId, { url: hit.dataUrl, loading: false, sec: hit.sec, errorMs: hit.errorMs, absMs });
      onDone?.();
      refreshPreview();
      return;
    }

    const prev = mediaCache.get(slotId);
    mediaCache.set(slotId, { url: prev?.url || '', loading: true, absMs });
    onDone?.();
    refreshPreview();

    try {
      const res = await window.reviewApi.videoFrame(review.meta.videoFile, absMs, review.meta.t0);
      if (slotReqSeq.get(slotId) !== seq) return;
      frameUrlMemo.set(cacheKey, res);
      if (frameUrlMemo.size > 64) frameUrlMemo.delete(frameUrlMemo.keys().next().value);
      mediaCache.set(slotId, { url: res.dataUrl, loading: false, sec: res.sec, errorMs: res.errorMs, absMs });
    } catch (e) {
      if (slotReqSeq.get(slotId) !== seq) return;
      mediaCache.set(slotId, { url: '', loading: false, error: e?.message || String(e), absMs });
    }
    onDone?.();
    refreshPreview();
  }

  async function pasteClipboardToSlot(slotId, dataUrl = '') {
    if (!review) return null;
    const saved = await window.reviewApi.savePastedImage({
      recordName: review.meta.name,
      slotId,
      ...(dataUrl ? { dataUrl } : {}),
    });
    if (!saved) {
      showBanner('剪贴板里没有图片，请先截图（Win+Shift+S）再粘贴', true);
      return null;
    }
    mediaCache.set(slotId, { url: saved.url, loading: false });
    return saved;
  }

  // ==================== 通用画面来源控件 ====================
  function renderVisualCtrl(hostEl, slotId, visual, focusRound, opts = {}) {
    const vidOk = canUseVideo();
    const curMode = visual.mode || 'board';
    const anchors = focusRound
      ? (focusRound.isBoss
          ? [{ id: 'prep', label: '休整末' }, { id: 'battle10', label: '+10s' }, { id: 'battle22', label: '+22s' }, { id: 'late', label: '收尾前' }]
          : [{ id: 'prep', label: '休整末' }, { id: 'start3', label: '+3s' }, { id: 'battle10', label: '+10s' }, { id: 'mid', label: '中段' }])
      : [];
    const media = mediaCache.get(slotId);
    const cropBtnHtml =
      `<button type="button" class="ed-mini-pill js-crop${visual.crop !== 'full' ? ' on' : ''}" data-crop="battle">含顶部层数栏 ✓</button>` +
      `<button type="button" class="ed-mini-pill js-crop${visual.crop === 'full' ? ' on' : ''}" data-crop="full">全画面</button>`;

    let tunerHtml = '';
    if (curMode === 'video') {
      const relStr = visual.absMs != null ? R.fmtClock(Math.max(0, visual.absMs - review.meta.t0)) : '--:--';
      tunerHtml =
        `<div class="ed-vis-tuner">` +
          anchors.map((a) => `<button type="button" class="ed-mini-pill js-anc" data-anc="${a.id}">${a.label}</button>`).join('') +
          `<button type="button" class="ed-mini-pill js-step" data-delta="-5000">-5s</button>` +
          `<button type="button" class="ed-mini-pill js-step" data-delta="-1000">-1s</button>` +
          `<span class="ed-vis-time">${relStr}${media?.loading ? ' 抽帧…' : ''}</span>` +
          `<button type="button" class="ed-mini-pill js-step" data-delta="1000">+1s</button>` +
          `<button type="button" class="ed-mini-pill js-step" data-delta="5000">+5s</button>` +
          cropBtnHtml +
          (media?.error ? `<span class="ed-vis-err">${R.esc(media.error)}</span>` : '') +
        `</div>`;
    } else if (curMode === 'image') {
      const fname = visual.imagePath ? visual.imagePath.split(/[\\/]/).pop() : '未选择图片';
      tunerHtml =
        `<div class="ed-vis-tuner">` +
          `<button type="button" class="ed-mini-pill on js-paste-img">📋 粘贴截图</button>` +
          `<button type="button" class="ed-mini-pill js-pick-img">选择文件…</button>` +
          `<span class="ed-vis-fname" title="${R.esc(visual.imagePath)}">${R.esc(fname)}</span>` +
          cropBtnHtml +
        `</div>`;
    }

    hostEl.innerHTML =
      `<div class="ed-vis-bar">` +
        `<div class="ed-seg">` +
          `<button type="button" data-vmode="video" class="${curMode === 'video' ? 'on' : ''}" ${vidOk ? '' : 'disabled'}>实机抽帧</button>` +
          `<button type="button" data-vmode="board" class="${curMode === 'board' ? 'on' : ''}">${opts.boardLabel || '战术棋盘'}</button>` +
          `<button type="button" data-vmode="image" class="${curMode === 'image' ? 'on' : ''}">本地/粘贴图</button>` +
        `</div>` +
        `<button type="button" class="st-btn mini js-quick-paste">📋 粘贴截图</button>` +
      `</div>` +
      tunerHtml;

    const rerender = () => renderVisualCtrl(hostEl, slotId, visual, focusRound, opts);
    const jumpId = opts.slideId || slotId;

    for (const b of hostEl.querySelectorAll('[data-vmode]')) {
      b.onclick = async () => {
        const nextMode = b.dataset.vmode;
        if (nextMode === 'image' && !visual.imagePath) {
          const picked = await window.reviewApi.pickImage();
          if (picked) { visual.imagePath = picked.path; mediaCache.set(slotId, { url: picked.url, loading: false }); }
        }
        visual.mode = nextMode;
        if (nextMode === 'video' && visual.absMs == null && focusRound) {
          visual.absMs = clampVideoAbsMs(review, defaultRoundAbsMs(review, focusRound, 'late'));
        }
        activeSlideId = jumpId;
        rerender();
        scheduleSave();
        await hydrateSlotMedia(slotId, visual, rerender);
        if (slotId === 'boss' && visual.mode === 'board' && draft.bossBroadcastVisual?.mode === 'same' && canUseVideo() && focusRound) {
          const fb = clampVideoAbsMs(review, defaultRoundAbsMs(review, focusRound, 'late'));
          draft.bossBroadcastVisual.absMs = fb;
          await hydrateSlotMedia('bossBroadcast', { mode: 'video', absMs: fb });
        }
      };
    }
    const doPaste = async () => {
      const saved = await pasteClipboardToSlot(slotId);
      if (!saved) return;
      visual.mode = 'image';
      visual.imagePath = saved.path;
      activeSlideId = jumpId;
      rerender();
      scheduleSave();
      refreshPreview();
    };
    hostEl.querySelector('.js-quick-paste').onclick = doPaste;
    const pb = hostEl.querySelector('.js-paste-img');
    if (pb) pb.onclick = doPaste;
    for (const b of hostEl.querySelectorAll('.js-anc')) {
      b.onclick = async () => {
        if (!focusRound) return;
        visual.absMs = clampVideoAbsMs(review, defaultRoundAbsMs(review, focusRound, b.dataset.anc));
        activeSlideId = jumpId;
        rerender();
        scheduleSave();
        await hydrateSlotMedia(slotId, visual, rerender);
        if (slotId === 'boss' && visual.mode === 'board' && draft.bossBroadcastVisual?.mode === 'same' && canUseVideo() && focusRound) {
          const fb = clampVideoAbsMs(review, defaultRoundAbsMs(review, focusRound, 'late'));
          draft.bossBroadcastVisual.absMs = fb;
          await hydrateSlotMedia('bossBroadcast', { mode: 'video', absMs: fb });
        }
      };
    }
    for (const b of hostEl.querySelectorAll('.js-step')) {
      b.onclick = async () => {
        visual.absMs = clampVideoAbsMs(review, (visual.absMs ?? review.meta.t0) + Number(b.dataset.delta));
        activeSlideId = jumpId;
        rerender();
        scheduleSave();
        await hydrateSlotMedia(slotId, visual, rerender);
        if (slotId === 'boss' && visual.mode === 'board' && draft.bossBroadcastVisual?.mode === 'same' && canUseVideo() && focusRound) {
          const fb = clampVideoAbsMs(review, defaultRoundAbsMs(review, focusRound, 'late'));
          draft.bossBroadcastVisual.absMs = fb;
          await hydrateSlotMedia('bossBroadcast', { mode: 'video', absMs: fb });
        }
      };
    }
    for (const b of hostEl.querySelectorAll('.js-crop')) {
      b.onclick = () => { visual.crop = b.dataset.crop; activeSlideId = jumpId; rerender(); scheduleSave(); refreshPreview(); };
    }
    const pickBtn = hostEl.querySelector('.js-pick-img');
    if (pickBtn) {
      pickBtn.onclick = async () => {
        const picked = await window.reviewApi.pickImage();
        if (!picked) return;
        visual.imagePath = picked.path;
        mediaCache.set(slotId, { url: picked.url, loading: false });
        activeSlideId = jumpId;
        rerender();
        scheduleSave();
        refreshPreview();
      };
    }
  }

  // ==================== P9 右侧播报特写独立控件 ====================
  function renderBossBroadcastCtrl(hostEl, focusRound) {
    const vidOk = canUseVideo();
    const bc = draft.bossBroadcastVisual;
    const media = mediaCache.get('bossBroadcast');
    let extraHtml = '';
    if (bc.mode === 'video') {
      const rel = bc.absMs != null ? R.fmtClock(Math.max(0, bc.absMs - review.meta.t0)) : '--:--';
      extraHtml = `<div class="ed-vis-tuner">` +
        `<button type="button" class="ed-mini-pill js-bstep" data-d="-5000">-5s</button>` +
        `<button type="button" class="ed-mini-pill js-bstep" data-d="-1000">-1s</button>` +
        `<span class="ed-vis-time">${rel}${media?.loading ? ' 抽帧…' : ''}</span>` +
        `<button type="button" class="ed-mini-pill js-bstep" data-d="1000">+1s</button>` +
        `<button type="button" class="ed-mini-pill js-bstep" data-d="5000">+5s</button>` +
        `</div>`;
    } else if (bc.mode === 'image') {
      extraHtml = `<div class="ed-vis-tuner">` +
        `<button type="button" class="ed-mini-pill on js-bpaste">📋 粘贴播报截图</button>` +
        `<button type="button" class="ed-mini-pill js-bpick">选择文件…</button>` +
        `<span class="ed-vis-fname">${R.esc(bc.imagePath ? bc.imagePath.split(/[\\/]/).pop() : '未选图')}</span>` +
        `</div>`;
    }

    hostEl.innerHTML =
      `<div class="ed-vis-bar">` +
        `<div class="ed-seg">` +
          `<button type="button" data-bcm="same" class="${bc.mode === 'same' ? 'on' : ''}">跟随主图自动裁切</button>` +
          `<button type="button" data-bcm="video" class="${bc.mode === 'video' ? 'on' : ''}" ${vidOk ? '' : 'disabled'}>独立抽帧裁切</button>` +
          `<button type="button" data-bcm="image" class="${bc.mode === 'image' ? 'on' : ''}">自定义贴图</button>` +
        `</div>` +
        `<button type="button" class="st-btn mini js-bqpaste">📋 粘贴播报图</button>` +
      `</div>` +
      extraHtml;

    const rerender = () => renderBossBroadcastCtrl(hostEl, focusRound);
    const doPaste = async () => {
      const saved = await pasteClipboardToSlot('bossBroadcast');
      if (!saved) return;
      bc.mode = 'image';
      bc.imagePath = saved.path;
      activeSlideId = 'boss';
      rerender();
      scheduleSave();
      refreshPreview();
    };
    hostEl.querySelector('.js-bqpaste').onclick = doPaste;
    const bp = hostEl.querySelector('.js-bpaste');
    if (bp) bp.onclick = doPaste;
    for (const b of hostEl.querySelectorAll('[data-bcm]')) {
      b.onclick = async () => {
        bc.mode = b.dataset.bcm;
        if (bc.mode === 'video' && focusRound) {
          const rStart = review.meta.t0 + focusRound.startMs;
          const rEnd = review.meta.t0 + focusRound.endMs + 2000;
          if (bc.absMs == null || bc.absMs < rStart || bc.absMs > rEnd) {
            bc.absMs = (draft.bossVisual.mode === 'video' && draft.bossVisual.absMs != null && draft.bossVisual.absMs >= rStart && draft.bossVisual.absMs <= rEnd)
              ? draft.bossVisual.absMs
              : clampVideoAbsMs(review, defaultRoundAbsMs(review, focusRound, 'late'));
          }
        }
        activeSlideId = 'boss';
        rerender();
        scheduleSave();
        if (bc.mode === 'same' && draft.bossVisual.mode === 'board' && canUseVideo() && focusRound) {
          const fallbackAbs = clampVideoAbsMs(review, defaultRoundAbsMs(review, focusRound, 'late'));
          bc.absMs = fallbackAbs;
          await hydrateSlotMedia('bossBroadcast', { mode: 'video', absMs: fallbackAbs }, rerender);
        } else {
          await hydrateSlotMedia('bossBroadcast', bc, rerender);
        }
      };
    }
    for (const b of hostEl.querySelectorAll('.js-bstep')) {
      b.onclick = async () => {
        bc.absMs = clampVideoAbsMs(review, (bc.absMs ?? review.meta.t0) + Number(b.dataset.d));
        activeSlideId = 'boss';
        rerender();
        scheduleSave();
        await hydrateSlotMedia('bossBroadcast', bc, rerender);
      };
    }
    const pick = hostEl.querySelector('.js-bpick');
    if (pick) {
      pick.onclick = async () => {
        const picked = await window.reviewApi.pickImage();
        if (!picked) return;
        bc.mode = 'image';
        bc.imagePath = picked.path;
        mediaCache.set('bossBroadcast', { url: picked.url, loading: false });
        activeSlideId = 'boss';
        rerender();
        scheduleSave();
        refreshPreview();
      };
    }
  }

  // ==================== 渲染各模块 ====================
  function renderOverview() {
    const badge = $('video-meta-badge');
    if (canUseVideo()) {
      badge.className = 'ed-video-badge ready';
      badge.textContent = `实机录像就绪 · ${videoMeta.width}×${videoMeta.height} @ ${videoMeta.fps}fps`;
    } else {
      badge.className = 'ed-video-badge';
      badge.textContent = '无同期录像（支持棋盘与粘贴截图）';
    }

    const host = $('page-toggles');
    host.innerHTML = '';
    for (const pd of PAGE_DEFS) {
      const on = draft.pages[pd.key] !== false;
      const lbl = document.createElement('label');
      lbl.className = 'ed-page-pill' + (on ? ' on' : '');
      lbl.innerHTML = `<input type="checkbox" ${on ? 'checked' : ''} /><span>${pd.label}</span>`;
      const chk = lbl.querySelector('input');
      chk.onchange = () => {
        draft.pages[pd.key] = chk.checked;
        lbl.classList.toggle('on', chk.checked);
        if (chk.checked) activeSlideId = pd.slideId;
        scheduleSave();
        refreshPreview();
      };
      host.appendChild(lbl);
    }

    const themeSel = $('sel-theme');
    themeSel.innerHTML = `<option value="auto">自动（按主盟约）</option>` +
      Object.entries(R.FACTION_THEMES)
        .filter(([k]) => k !== 'default')
        .map(([k, v]) => `<option value="${k}">${v.label}</option>`)
        .join('');
    themeSel.value = draft.themeKey || 'auto';
    $('chk-routes').checked = draft.showRoutes !== false;
    $('chk-compact').checked = draft.compactMerge !== false;
  }

  function renderP1Cover() {
    $('in-title').value = draft.title;
    $('in-subtitle').value = draft.subtitle;
    const cf = draft.coverFocus || 'orbs';
    const seg = $('cover-focus-seg');
    if (seg) {
      for (const b of seg.children) b.classList.toggle('on', b.dataset.cf === cf);
    }
    const focusRd = review.rounds.find((r) => r.round === draft.bossRound) || review.rounds.at(-1);
    renderVisualCtrl($('cover-visual-ctrl'), 'cover', draft.coverVisual, focusRd, { slideId: 'cover', boardLabel: '终局棋盘' });
  }

  function renderP2Proof() {
    const vidOk = canUseVideo();
    const host = $('proof-shots-ctrl');
    host.innerHTML = '';
    (draft.proof.shots || []).forEach((s, idx) => {
      const row = document.createElement('div');
      row.className = 'ed-proof-row';
      const rel = s.absMs != null ? R.fmtClock(Math.max(0, s.absMs - review.meta.t0)) : '--:--';
      const media = mediaCache.get(s.id);
      row.innerHTML =
        `<div class="ed-proof-row-top">` +
          `<label class="ed-chk"><input type="checkbox" class="js-en" ${s.enabled ? 'checked' : ''} /> 层数条${idx + 1}</label>` +
          `<input type="text" class="js-lbl" value="${R.esc(s.label)}" placeholder="小标（如：R15）" />` +
          `<div class="ed-seg">` +
            `<button type="button" class="js-pmode${s.mode === 'video' ? ' on' : ''}" data-m="video" ${vidOk ? '' : 'disabled'}>抽帧</button>` +
            `<button type="button" class="js-pmode${s.mode === 'image' ? ' on' : ''}" data-m="image">图片</button>` +
          `</div>` +
          `<button type="button" class="ed-mini-pill js-ppaste">📋 粘贴</button>` +
        `</div>` +
        `<div class="ed-vis-mini-row">` +
          (s.mode === 'video'
            ? `<button type="button" class="ed-mini-pill js-pstep" data-d="-10000">-10s</button>` +
              `<button type="button" class="ed-mini-pill js-pstep" data-d="-2000">-2s</button>` +
              `<span class="ed-vis-time">${rel}${media?.loading ? '…' : ''}</span>` +
              `<button type="button" class="ed-mini-pill js-pstep" data-d="2000">+2s</button>` +
              `<button type="button" class="ed-mini-pill js-pstep" data-d="10000">+10s</button>`
            : `<button type="button" class="ed-mini-pill js-ppick">选择文件…</button>` +
              `<span class="ed-vis-fname">${R.esc(s.imagePath ? s.imagePath.split(/[\\/]/).pop() : '未选图')}</span>`) +
          `<button type="button" class="ed-mini-pill js-pcrop${s.crop !== 'full' ? ' on' : ''}">${s.crop === 'full' ? '不裁切' : '仅顶部层数栏 ✓'}</button>` +
        `</div>`;

      row.querySelector('.js-en').onchange = (e) => {
        s.enabled = e.target.checked;
        activeSlideId = 'proof';
        scheduleSave();
        if (s.enabled && !mediaCache.get(s.id)?.url) void hydrateSlotMedia(s.id, s, renderP2Proof);
        else refreshPreview();
      };
      row.querySelector('.js-lbl').oninput = (e) => { s.label = e.target.value; activeSlideId = 'proof'; scheduleSave(); refreshPreview(); };
      for (const b of row.querySelectorAll('.js-pmode')) {
        b.onclick = async () => {
          s.mode = b.dataset.m;
          if (s.mode === 'video' && s.absMs == null) s.absMs = clampVideoAbsMs(review, defaultRoundAbsMs(review, review.rounds.at(-1), 'late'));
          activeSlideId = 'proof';
          renderP2Proof();
          scheduleSave();
          await hydrateSlotMedia(s.id, s, renderP2Proof);
        };
      }
      row.querySelector('.js-ppaste').onclick = async () => {
        const saved = await pasteClipboardToSlot(s.id);
        if (!saved) return;
        s.enabled = true; s.mode = 'image'; s.imagePath = saved.path;
        activeSlideId = 'proof';
        renderP2Proof();
        scheduleSave();
        refreshPreview();
      };
      for (const b of row.querySelectorAll('.js-pstep')) {
        b.onclick = async () => {
          s.absMs = clampVideoAbsMs(review, (s.absMs ?? review.meta.t0) + Number(b.dataset.d));
          activeSlideId = 'proof';
          renderP2Proof();
          scheduleSave();
          await hydrateSlotMedia(s.id, s, renderP2Proof);
        };
      }
      const pickB = row.querySelector('.js-ppick');
      if (pickB) pickB.onclick = async () => {
        const picked = await window.reviewApi.pickImage();
        if (!picked) return;
        s.enabled = true; s.mode = 'image'; s.imagePath = picked.path;
        mediaCache.set(s.id, { url: picked.url, loading: false });
        activeSlideId = 'proof';
        renderP2Proof();
        scheduleSave();
        refreshPreview();
      };
      row.querySelector('.js-pcrop').onclick = () => {
        s.crop = s.crop === 'full' ? 'bond-strip' : 'full';
        activeSlideId = 'proof';
        renderP2Proof();
        scheduleSave();
        refreshPreview();
      };
      host.appendChild(row);
    });

    for (const b of $('proof-rec-src').children) b.classList.toggle('on', b.dataset.src === draft.proof.recordSource);
    for (const b of $('proof-curve-src').children) b.classList.toggle('on', b.dataset.src === draft.proof.curveSource);
    for (const b of $('proof-chart-data-src').children) b.classList.toggle('on', b.dataset.dsrc === (draft.proof.chartDataSource || 'auto'));
    for (const b of $('proof-chart-filter').children) b.classList.toggle('on', b.dataset.flt === (draft.proof.chartFilter || 'bond'));
    $('proof-rec-file').textContent = draft.proof.recordImagePath ? draft.proof.recordImagePath.split(/[\\/]/).pop() : '';
    $('proof-curve-file').textContent = draft.proof.curveImagePath ? draft.proof.curveImagePath.split(/[\\/]/).pop() : '';
    $('in-proof-note').value = draft.proof.note || '';

    // 渲染多局候选场次勾选条（点击隐藏/显示任意单局）
    const ds = R.collectMultiMatchPoints(review, draft, { historyStats, sklandStatus });
    const chipsHost = $('proof-match-chips');
    chipsHost.innerHTML = '';
    const hidden = new Set(draft.proof.hiddenMatchIds || []);
    if (ds.allCandidates.length) {
      for (const c of ds.allCandidates) {
        const on = !hidden.has(c.id);
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'ed-match-chip' + (on ? ' on' : '');
        btn.textContent = `${on ? '✓ ' : ''}${c.label} ${c.bondName || ''} ${c.layer}层${c.win ? '' : '(未通)'}`;
        btn.title = `${c.fullDate} · ${c.strategy} · 点击切换是否在折线图中显示`;
        btn.onclick = () => {
          const arr = draft.proof.hiddenMatchIds || (draft.proof.hiddenMatchIds = []);
          const i = arr.indexOf(c.id);
          if (i >= 0) arr.splice(i, 1);
          else arr.push(c.id);
          activeSlideId = 'proof';
          renderP2Proof();
          scheduleSave();
          refreshPreview();
        };
        chipsHost.appendChild(btn);
      }
    } else {
      chipsHost.innerHTML = '<span class="ed-hint">当前筛选无符合场次，可切换数据源或筛选范围</span>';
    }

    renderSklandBox();
  }

  function renderSklandBox() {
    const txt = $('skland-status-text');
    const fetchBtn = $('btn-skland-fetch');
    if (sklandStatus?.configured) {
      const c = sklandStatus.cached;
      txt.textContent = c
        ? `森空岛已同步：${c.nickName}（${c.totalGames} 场 · 最高 ${c.bestBondLayer} 层）`
        : `森空岛已绑定：${sklandStatus.nickName || '博士'}（点右侧拉取）`;
      fetchBtn.hidden = false;
    } else {
      txt.textContent = '森空岛：未配置（配置后可拉取官方多局层数）';
      fetchBtn.hidden = true;
    }
  }

  function renderP3Strategy() {
    const strat = review.strategy;
    $('strat-sum-desc').textContent = `${strat ? (strat.band || strat.name) : '策略'} · ${draft.upgradeSteps.length} 行升本阵容`;
    $('strat-info-bar').innerHTML = strat
      ? `<b>${R.esc(strat.band || strat.name)}${strat.band && strat.name ? ` · ${R.esc(strat.name)}` : ''}</b>：${R.esc(strat.desc || '')}`
      : '未识别到策略指令';
    $('chk-strat-desc').checked = draft.showOfficialStrategyDesc !== false;
    $('in-strategy-note').value = draft.strategyNote || '';

    const host = $('upgrade-steps-list');
    host.innerHTML = '';
    draft.upgradeSteps.forEach((st, idx) => {
      const row = document.createElement('div');
      row.className = 'ed-upg-row';
      row.innerHTML =
        `<input type="number" class="js-r" min="1" max="20" value="${st.round}" title="回合数（自动拉取该回合阵容）" />` +
        `<input type="number" class="js-t" min="1" max="6" value="${st.term}" title="本数" />` +
        `<input type="text" class="js-n" value="${R.esc(st.note)}" placeholder="可选简注（留空仅展示面板阵容与盟约）" />` +
        `<button type="button" class="st-btn mini danger js-del">×</button>`;
      row.querySelector('.js-r').oninput = (e) => { st.round = Math.max(1, Number(e.target.value) || 1); activeSlideId = 'strategy'; scheduleSave(); refreshPreview(); };
      row.querySelector('.js-t').oninput = (e) => { st.term = Math.max(1, Math.min(6, Number(e.target.value) || 2)); activeSlideId = 'strategy'; scheduleSave(); refreshPreview(); };
      row.querySelector('.js-n').oninput = (e) => { st.note = e.target.value; activeSlideId = 'strategy'; scheduleSave(); refreshPreview(); };
      row.querySelector('.js-del').onclick = () => { draft.upgradeSteps.splice(idx, 1); activeSlideId = 'strategy'; renderP3Strategy(); scheduleSave(); refreshPreview(); };
      host.appendChild(row);
    });
  }

  function renderP4Operators() {
    $('chk-op-traits').checked = draft.showOfficialTraits !== false;
    if (!Array.isArray(draft.opGroups) || !draft.opGroups.length) {
      draft.opGroups = R.resolveOpGroups(draft);
    }
    if (!Array.isArray(draft.extraOperators)) draft.extraOperators = [];

    const grpHost = $('op-groups-ctrl');
    grpHost.innerHTML = '';
    draft.opGroups.forEach((grp, gIdx) => {
      const row = document.createElement('div');
      row.className = 'ed-op-grp-row';
      row.innerHTML =
        `<span class="ed-hint" style="min-width:36px">小标${gIdx + 1}</span>` +
        `<input type="text" class="ed-h-in js-gt" value="${R.esc(grp.title)}" placeholder="分组小标（清空隐藏）" />` +
        `<div class="ed-seg">` +
          `<button type="button" class="js-gmode${grp.mode !== 'cluster' ? ' on' : ''}" data-m="individual" title="每人独立展示特质与右侧单头像">逐人详列</button>` +
          `<button type="button" class="js-gmode${grp.mode === 'cluster' ? ' on' : ''}" data-m="cluster" title="左侧合并成段 + 右侧对称几何头像阵">成组聚簇</button>` +
        `</div>` +
        `<button type="button" class="st-btn mini js-gup" ${gIdx === 0 ? 'disabled' : ''} title="上移分组">↑</button>` +
        `<button type="button" class="st-btn mini js-gdn" ${gIdx === draft.opGroups.length - 1 ? 'disabled' : ''} title="下移分组">↓</button>` +
        (draft.opGroups.length > 1 ? `<button type="button" class="st-btn mini danger js-gdel" title="删除分组（组内干员自动并入第一组）">×</button>` : '');

      row.querySelector('.js-gt').oninput = (e) => {
        grp.title = e.target.value;
        activeSlideId = 'operators';
        scheduleSave();
        for (const opt of $('op-list').querySelectorAll(`select.js-grp option[value="${grp.id}"]`)) {
          opt.textContent = grp.title.trim() || `分组${gIdx + 1}(无标题)`;
        }
        refreshPreview();
      };
      for (const b of row.querySelectorAll('.js-gmode')) {
        b.onclick = () => {
          grp.mode = b.dataset.m;
          activeSlideId = 'operators';
          renderP4Operators();
          scheduleSave();
          refreshPreview();
        };
      }
      row.querySelector('.js-gup').onclick = () => {
        if (gIdx <= 0) return;
        [draft.opGroups[gIdx - 1], draft.opGroups[gIdx]] = [draft.opGroups[gIdx], draft.opGroups[gIdx - 1]];
        activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
      };
      row.querySelector('.js-gdn').onclick = () => {
        if (gIdx >= draft.opGroups.length - 1) return;
        [draft.opGroups[gIdx], draft.opGroups[gIdx + 1]] = [draft.opGroups[gIdx + 1], draft.opGroups[gIdx]];
        activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
      };
      const delBtn = row.querySelector('.js-gdel');
      if (delBtn) {
        delBtn.onclick = () => {
          const removedId = grp.id;
          draft.opGroups.splice(gIdx, 1);
          const fallbackId = draft.opGroups[0]?.id || 'grp-1';
          for (const c of Object.values(draft.operators)) {
            if (c && c.groupId === removedId) c.groupId = fallbackId;
          }
          activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
        };
      }
      grpHost.appendChild(row);
    });

    const allOps = R.resolveAllOperators(review, draft);
    const existingNames = new Set(allOps.map((o) => o.name));
    const opCatalog = review.operatorCatalog || [];
    const extraSel = $('sel-extra-op');
    if (extraSel) {
      extraSel.innerHTML = opCatalog
        .filter((o) => !existingNames.has(o.name))
        .map((o) => `<option value="${R.esc(o.name)}">${R.roman(o.tier)}阶 · ${R.esc(o.name)}</option>`)
        .join('') || '<option value="">无更多干员</option>';
    }

    const checkedSorted = allOps.filter((o) => draft.operators[o.name]?.checked).sort((a, b) => a.order - b.order);
    checkedSorted.forEach((o, i) => { if (draft.operators[o.name]) draft.operators[o.name].order = i; });
    const uncheckedOps = allOps.filter((o) => !draft.operators[o.name]?.checked);
    const displayList = [...checkedSorted, ...uncheckedOps];

    const host = $('op-list');
    host.innerHTML = '';
    $('op-count-hint').textContent = `已选 ${checkedSorted.length} 名 · ${draft.opGroups.length} 个小标分组`;

    const eqCatalog = review.equipmentCatalog || [];
    const baseOpMap = new Map((review.operators || []).map((o) => [o.name, o]));

    displayList.forEach((op) => {
      const baseOp = baseOpMap.get(op.name);
      const baseEquips = baseOp?.equips || [];
      const defaultGrp = R.CARRY_ROLES.has(op.suggestedRole) ? draft.opGroups[0].id : (draft.opGroups[1]?.id || draft.opGroups[0].id);
      const cfg = draft.operators[op.name] || {
        checked: false,
        groupId: defaultGrp,
        order: op.order ?? 99,
        elite: Boolean(op.elite),
        equips: [...baseEquips],
        role: op.suggestedRole || '成型组件',
        traitMode: op.elite ? 'elite' : 'normal',
        traitText: '',
        note: '',
      };
      if (!Array.isArray(cfg.equips)) cfg.equips = [...baseEquips];
      if (typeof cfg.elite !== 'boolean') cfg.elite = Boolean(op.elite);
      if (!cfg.groupId || !draft.opGroups.some((g) => g.id === cfg.groupId)) cfg.groupId = defaultGrp;
      draft.operators[op.name] = cfg;

      const chkIdx = checkedSorted.findIndex((x) => x.name === op.name);
      const card = document.createElement('div');
      card.className = 'ed-op' + (cfg.checked ? ' on' : '') + (op.inFinalBoard || op.isExtra ? '' : ' early');
      const c = TIER_C[op.tier] || TIER_C[0];
      const dmgTxt = op.bossDamage > 0 ? ` · Boss ${R.fmtDmg(op.bossDamage)}` : '';
      const statusTxt = op.isExtra ? '局外补充' : (op.inFinalBoard ? '终局在场' : `R${op.firstRound} 过渡`);
      const activeTrait = cfg.traitMode === 'elite' ? (op.traitElite || op.traitNormal) : (op.traitNormal || op.traitElite);

      const grpOptions = draft.opGroups.map((g, gi) =>
        `<option value="${R.esc(g.id)}"${cfg.groupId === g.id ? ' selected' : ''}>${R.esc(g.title.trim() || `分组${gi + 1}(无标题)`)}</option>`,
      ).join('');

      const eqModified = !op.isExtra && JSON.stringify(cfg.equips) !== JSON.stringify(baseEquips);
      const eqPillsHtml = cfg.equips.map((eq, ei) =>
        `<span class="ed-eq-pill"><img src="${R.equipUrl(eq)}" alt="" onerror="this.remove()">${R.esc(eq)}<button type="button" class="js-eq-dup" data-ei="${ei}" title="再穿一件同名装备">+</button><button type="button" class="js-eq-del" data-ei="${ei}" title="移除该装备">×</button></span>`,
      ).join('');
      const eqAddOptions = eqCatalog
        .map((e) => `<option value="${R.esc(e.name)}">${R.esc(e.name)}</option>`)
        .join('');

      card.innerHTML =
        `<div class="ed-op-top">` +
          `<label style="display:inline-flex;align-items:center;gap:6px;cursor:pointer;flex:1;min-width:125px">` +
            `<input type="checkbox" class="js-chk" ${cfg.checked ? 'checked' : ''} />` +
            `<span class="ed-op-av" style="--c:${c}">${op.av ? `<img src="${R.avatarUrl(op.av)}" alt="" onerror="this.remove()">` : R.esc(op.name.slice(0, 1))}${cfg.elite ? '<i>★</i>' : ''}</span>` +
            `<div class="ed-op-info" title="${R.esc(op.standInFor ? `${op.name}（替补·${op.standInFor}）` : op.name)}"><b>${R.esc(op.name)}${op.isDiy ? '（自选）' : ''}${op.standInFor ? `（替补·${R.esc(op.standInFor)}）` : ''}</b><small>${statusTxt}${R.esc(dmgTxt)}</small></div>` +
          `</label>` +
          `<div class="ed-op-controls">` +
            `<select class="js-grp" title="归属小标分组">${grpOptions}</select>` +
            (cfg.checked
              ? `<button type="button" class="st-btn mini js-oup" ${chkIdx <= 0 ? 'disabled' : ''} title="上移干员顺序">↑</button>` +
                `<button type="button" class="st-btn mini js-odn" ${chkIdx < 0 || chkIdx >= checkedSorted.length - 1 ? 'disabled' : ''} title="下移干员顺序">↓</button>` +
                `<label class="ed-chk" title="切换精锐金星标识"><input type="checkbox" class="js-elite" ${cfg.elite ? 'checked' : ''} />★</label>`
              : '') +
            (op.traitElite && op.traitNormal
              ? `<select class="js-tmode"><option value="elite"${cfg.traitMode === 'elite' ? ' selected' : ''}>精锐特质</option><option value="normal"${cfg.traitMode === 'normal' ? ' selected' : ''}>普通特质</option></select>`
              : '') +
            (op.isExtra ? `<button type="button" class="st-btn mini danger js-extra-del" title="移除局外干员">移除</button>` : '') +
            `<input type="text" class="js-note" value="${R.esc(cfg.note)}" placeholder="你的点评（支持 **高亮**，留空不显示）" />` +
          `</div>` +
        `</div>` +
        (cfg.checked
          ? `<div class="ed-op-eq-bar">` +
              `<span class="ed-hint">装备：</span>` +
              (eqPillsHtml || '<span class="ed-hint">无装备</span>') +
              `<select class="ed-eq-sel js-eq-add"><option value="">+ 添加/替换装备…</option>${eqAddOptions}</select>` +
              (eqModified ? `<button type="button" class="ed-mini-pill js-eq-reset" title="恢复本局实战穿戴（${R.esc(baseEquips.join('、') || '无')}）">↻ 实穿</button>` : '') +
            `</div>` +
            `<textarea class="ed-op-trait-edit js-trait" rows="2" placeholder="${R.esc(activeTrait || '留空则按顶部开关决定是否显示官方特质；填写则覆盖特质说明')}">${R.esc(cfg.traitText)}</textarea>`
          : '');

      card.querySelector('.js-chk').onchange = (e) => {
        cfg.checked = e.target.checked;
        if (cfg.checked) cfg.order = checkedSorted.length;
        activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
      };
      card.querySelector('.js-grp').onchange = (e) => {
        cfg.groupId = e.target.value;
        activeSlideId = 'operators'; scheduleSave(); refreshPreview();
      };
      const oup = card.querySelector('.js-oup');
      if (oup) oup.onclick = () => {
        if (chkIdx <= 0) return;
        const prevOp = checkedSorted[chkIdx - 1];
        draft.operators[prevOp.name].order = chkIdx;
        cfg.order = chkIdx - 1;
        activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
      };
      const odn = card.querySelector('.js-odn');
      if (odn) odn.onclick = () => {
        if (chkIdx < 0 || chkIdx >= checkedSorted.length - 1) return;
        const nextOp = checkedSorted[chkIdx + 1];
        draft.operators[nextOp.name].order = chkIdx;
        cfg.order = chkIdx + 1;
        activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
      };
      const eliteChk = card.querySelector('.js-elite');
      if (eliteChk) eliteChk.onchange = (e) => {
        cfg.elite = e.target.checked;
        cfg.traitMode = cfg.elite ? 'elite' : 'normal';
        activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
      };
      const extraDel = card.querySelector('.js-extra-del');
      if (extraDel) extraDel.onclick = () => {
        draft.extraOperators = (draft.extraOperators || []).filter((x) => x !== op.name);
        delete draft.operators[op.name];
        activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
      };
      const tm = card.querySelector('.js-tmode');
      if (tm) tm.onchange = (e) => { cfg.traitMode = e.target.value; activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview(); };
      card.querySelector('.js-note').oninput = (e) => { cfg.note = e.target.value; activeSlideId = 'operators'; scheduleSave(); refreshPreview(); };

      for (const dp of card.querySelectorAll('.js-eq-dup')) {
        dp.onclick = () => {
          const ei = Number(dp.dataset.ei);
          const nm = cfg.equips[ei];
          if (nm) cfg.equips.splice(ei + 1, 0, nm);
          activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
        };
      }
      for (const db of card.querySelectorAll('.js-eq-del')) {
        db.onclick = () => {
          const ei = Number(db.dataset.ei);
          cfg.equips.splice(ei, 1);
          activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
        };
      }
      const eqAdd = card.querySelector('.js-eq-add');
      if (eqAdd) eqAdd.onchange = (e) => {
        const val = e.target.value;
        if (!val) return;
        cfg.equips.push(val);
        e.target.value = '';
        activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
      };
      const eqReset = card.querySelector('.js-eq-reset');
      if (eqReset) eqReset.onclick = () => {
        cfg.equips = [...baseEquips];
        activeSlideId = 'operators'; renderP4Operators(); scheduleSave(); refreshPreview();
      };
      const tr = card.querySelector('.js-trait');
      if (tr) tr.oninput = (e) => { cfg.traitText = e.target.value; activeSlideId = 'operators'; scheduleSave(); refreshPreview(); };
      host.appendChild(card);
    });
  }

  function renderP5SubBonds() {
    $('chk-bond-desc').checked = draft.showBondDesc !== false;
    const catalog = review.covenantCatalog || [];
    const byId = new Map(catalog.map((c) => [c.id, c]));
    const sel = $('sel-add-bond');
    const chosenIds = new Set(draft.subBonds.map((s) => s.id));
    sel.innerHTML = catalog
      .filter((c) => !chosenIds.has(c.id))
      .map((c) => `<option value="${c.id}">${c.name}${c.activeInMatch ? `（实战${c.peakStackInMatch ? `${c.peakStackInMatch}层` : '激活'}）` : ''}</option>`)
      .join('') || '<option value="">已全部添加</option>';

    $('subbond-count-hint').textContent = `已选 ${draft.subBonds.length} 个（超长自动拆页）`;
    $('in-subbond-note').value = draft.subBondNote || '';

    const host = $('subbond-list');
    host.innerHTML = '';
    draft.subBonds.forEach((item, idx) => {
      const def = byId.get(item.id);
      if (!def) return;
      const card = document.createElement('div');
      card.className = 'ed-sb-card';
      const opBtns = def.members.map((m) => {
        const on = (item.ops || []).includes(m.name);
        return `<button type="button" class="ed-sb-opbtn${on ? ' on' : ''}" data-op="${R.esc(m.name)}">` +
          `${m.av ? `<img src="${R.avatarUrl(m.av)}" alt="" onerror="this.remove()">` : ''}${R.esc(m.name)}${m.played ? '·实战' : ''}</button>`;
      }).join('');
      card.innerHTML =
        `<div class="ed-sb-head">` +
          `<span class="ed-sb-ico"><i class="k-bond-ico" style="--icon:url('${R.bondUrl(def.id)}')"></i></span>` +
          `<b>${R.esc(def.name)}</b>` +
          `<span class="ed-hint">${def.tiers.join('/')}人 · 已选 ${(item.ops || []).length}/${def.members.length} 名</span>` +
          `<button type="button" class="st-btn mini js-sb-played" style="margin-left:auto" title="只选本局实战上场干员">仅实战</button>` +
          `<button type="button" class="st-btn mini js-sb-clear" title="清空已选干员">清空</button>` +
          `<button type="button" class="st-btn mini danger js-del">移除</button>` +
        `</div>` +
        `<div class="ed-sb-desc" style="white-space:pre-line">${R.esc(def.desc)}</div>` +
        `<div class="ed-sb-ops">${opBtns || '<span class="ed-hint">无固定干员池</span>'}</div>` +
        `<input type="text" class="ed-r-note js-note" value="${R.esc(item.note || '')}" placeholder="可选简评（留空不显示，支持 **高亮**）" />`;

      card.querySelector('.js-del').onclick = () => { draft.subBonds.splice(idx, 1); activeSlideId = 'subBonds'; renderP5SubBonds(); scheduleSave(); refreshPreview(); };
      card.querySelector('.js-sb-played').onclick = () => {
        item.ops = def.members.filter((m) => m.played).map((m) => m.name);
        activeSlideId = 'subBonds'; renderP5SubBonds(); scheduleSave(); refreshPreview();
      };
      card.querySelector('.js-sb-clear').onclick = () => {
        item.ops = [];
        activeSlideId = 'subBonds'; renderP5SubBonds(); scheduleSave(); refreshPreview();
      };
      for (const b of card.querySelectorAll('.ed-sb-opbtn')) {
        b.onclick = () => {
          const nm = b.dataset.op;
          if (!Array.isArray(item.ops)) item.ops = [];
          const i = item.ops.indexOf(nm);
          if (i >= 0) item.ops.splice(i, 1);
          else item.ops.push(nm);
          activeSlideId = 'subBonds';
          renderP5SubBonds();
          scheduleSave();
          refreshPreview();
        };
      }
      card.querySelector('.js-note').oninput = (e) => { item.note = e.target.value; activeSlideId = 'subBonds'; scheduleSave(); refreshPreview(); };
      host.appendChild(card);
    });
  }

  function renderStageCard(host, opts) {
    const { badge, badgeCls, slideId, roundNo, onRoundChange, noteValue, onNoteChange, removable, onRemove } = opts;
    const rd = review.rounds.find((r) => r.round === roundNo);
    const nonBossRounds = review.rounds.filter((r) => !r.isBoss);
    const roundOptions = (opts.allowBoss ? review.rounds : nonBossRounds.length ? nonBossRounds : review.rounds)
      .map((r) => `<option value="${r.round}"${r.round === roundNo ? ' selected' : ''}>R${r.round}${r.summary.enemyTypeName ? ` · ${r.summary.enemyTypeName}波` : r.summary.bossName ? ` · ${r.summary.bossName}` : ''}${r.summary.hpLoss > 0 ? ` (-${r.summary.hpLoss})` : ''}</option>`)
      .join('');

    const box = document.createElement('div');
    box.className = 'ed-round';
    if (!rd) {
      box.innerHTML = `<div class="ed-r-head"><div class="ed-r-left"><span class="ed-pbadge ${badgeCls}">${badge}</span>` +
        `<select class="ed-select-sm js-rsel"><option value="">未选择回合</option>${roundOptions}</select></div></div>`;
      box.querySelector('.js-rsel').onchange = (e) => onRoundChange(Number(e.target.value) || null);
      host.appendChild(box);
      return;
    }

    const cfg = draft.rounds[rd.round] || { note: '', fullBoss: rd.isBoss, eventIds: [], visual: { mode: 'board', absMs: null, crop: 'battle', imagePath: '' } };
    draft.rounds[rd.round] = cfg;
    const slotId = `r${rd.round}`;
    const vidOk = canUseVideo();
    const vMode = cfg.visual.mode || 'board';

    const renderMiniVisual = () => {
      const v = cfg.visual;
      if (v.mode === 'video' || v.mode === 'image') {
        const bdg = v.mode === 'video' && v.absMs != null ? `R${rd.round} · ${R.fmtClock(Math.max(0, v.absMs - review.meta.t0))}` : '实机图';
        const shot = R.renderShotHTML(mediaCache.get(slotId), v, bdg, 'round');
        const m = mediaCache.get(slotId);
        if (v.mode === 'video') {
          const rel = v.absMs != null ? R.fmtClock(Math.max(0, v.absMs - review.meta.t0)) : '--:--';
          const ancs = [{ id: 'prep', t: '休整末' }, { id: 'start3', t: '+3s' }, { id: 'battle10', t: '+10s' }, { id: 'mid', t: '中段' }];
          return shot +
            `<div class="ed-vis-mini-tuner">` +
              `<div class="ed-vis-mini-row">${ancs.map((a) => `<button type="button" class="ed-mini-pill js-r-anc" data-anc="${a.id}">${a.t}</button>`).join('')}` +
              `<button type="button" class="ed-mini-pill js-r-crop${v.crop !== 'full' ? ' on' : ''}">${v.crop === 'full' ? '全图' : '含层数栏'}</button></div>` +
              `<div class="ed-vis-mini-row"><button type="button" class="ed-mini-pill js-r-step" data-d="-5000">-5s</button><button type="button" class="ed-mini-pill js-r-step" data-d="-1000">-1s</button>` +
              `<span class="ed-vis-time">${rel}${m?.loading ? '…' : ''}</span>` +
              `<button type="button" class="ed-mini-pill js-r-step" data-d="1000">+1s</button><button type="button" class="ed-mini-pill js-r-step" data-d="5000">+5s</button></div>` +
            `</div>`;
        }
        return shot +
          `<div class="ed-vis-mini-tuner"><div class="ed-vis-mini-row">` +
            `<button type="button" class="ed-mini-pill on js-r-paste">📋 粘贴</button>` +
            `<button type="button" class="ed-mini-pill js-r-pick">换图…</button>` +
            `<button type="button" class="ed-mini-pill js-r-crop${v.crop !== 'full' ? ' on' : ''}">${v.crop === 'full' ? '全图' : '含层数栏'}</button>` +
          `</div></div>`;
      }
      return R.renderBoardHTML(rd.preBattleState, terrainCache, routeData, {
        fullBoss: Boolean(rd.isBoss && cfg.fullBoss),
        showRoutes: draft.showRoutes !== false,
      });
    };

    const st = rd.preBattleState;
    const enemyChips = [
      ...(st.bounty ? [`<span class="ed-r-echip">悬赏·${R.esc(st.bounty.name)} +${st.bounty.count}</span>`] : []),
      ...(st.wave?.enemies || []).slice(0, 5).map((e) => `<span class="ed-r-echip"><img src="${R.enemyUrl(e.id)}" alt="" onerror="this.remove()">${R.esc(e.name)} ×${e.count}</span>`),
    ].join('');

    const hKey = opts.hKey || `roundTitle_${rd.round}`;
    const defStageH = defaultHeadingForKey(hKey);
    const curStageH = typeof draft.headings?.[hKey] === 'string' ? draft.headings[hKey] : defStageH;

    box.innerHTML =
      `<div class="ed-r-head">` +
        `<div class="ed-r-left">` +
          `<span class="ed-pbadge ${badgeCls}">${badge}</span>` +
          `<input type="text" class="ed-h-in js-stg-h" style="width:108px" value="${R.esc(curStageH)}" placeholder="阶段标题" title="修改该阶段子标题（清空可隐藏）" />` +
          `<select class="ed-select-sm js-rsel">${roundOptions}</select>` +
          `<span class="ed-r-stat">${rd.summary.term ?? '—'}本 · HP${rd.summary.hpEnd ?? '—'}</span>` +
        `</div>` +
        `<div class="ed-r-right">` +
          `<div class="ed-seg js-r-vmode">` +
            `<button type="button" data-vmode="video" class="${vMode === 'video' ? 'on' : ''}" ${vidOk ? '' : 'disabled'}>实机图</button>` +
            `<button type="button" data-vmode="board" class="${vMode === 'board' ? 'on' : ''}">战术图</button>` +
            `<button type="button" data-vmode="image" class="${vMode === 'image' ? 'on' : ''}">本地图</button>` +
          `</div>` +
          `<button type="button" class="st-btn mini js-r-qpaste" title="粘贴截图">📋</button>` +
          `<button type="button" class="st-btn mini js-r-pv">预览 ↗</button>` +
          (removable ? `<button type="button" class="st-btn mini danger js-r-del">×</button>` : '') +
        `</div>` +
      `</div>` +
      `<div class="ed-r-body">` +
        `<div class="ed-r-board">${renderMiniVisual()}</div>` +
        `<div class="ed-r-info">` +
          (enemyChips ? `<div class="ed-r-enemies">${enemyChips}</div>` : '<div class="dim">本波敌情按实战自动展示</div>') +
          `<input class="ed-r-note" type="text" value="${R.esc(noteValue)}" placeholder="可选笔记（留空不占位，支持 **高亮**）…" />` +
        `</div>` +
      `</div>`;

    const boardSlot = box.querySelector('.ed-r-board');
    const doPaste = async () => {
      const saved = await pasteClipboardToSlot(slotId);
      if (!saved) return;
      cfg.visual.mode = 'image'; cfg.visual.imagePath = saved.path;
      activeSlideId = slideId;
      renderP6ToP8Stages(); scheduleSave(); refreshPreview();
    };
    const bindMini = () => {
      for (const b of boardSlot.querySelectorAll('.js-r-anc')) {
        b.onclick = async () => {
          cfg.visual.absMs = clampVideoAbsMs(review, defaultRoundAbsMs(review, rd, b.dataset.anc));
          activeSlideId = slideId; refreshMini(); scheduleSave(); await hydrateSlotMedia(slotId, cfg.visual, refreshMini);
        };
      }
      for (const b of boardSlot.querySelectorAll('.js-r-step')) {
        b.onclick = async () => {
          cfg.visual.absMs = clampVideoAbsMs(review, (cfg.visual.absMs ?? defaultRoundAbsMs(review, rd, 'battle10')) + Number(b.dataset.d));
          activeSlideId = slideId; refreshMini(); scheduleSave(); await hydrateSlotMedia(slotId, cfg.visual, refreshMini);
        };
      }
      const cropBtn = boardSlot.querySelector('.js-r-crop');
      if (cropBtn) cropBtn.onclick = () => { cfg.visual.crop = cfg.visual.crop === 'full' ? 'battle' : 'full'; activeSlideId = slideId; refreshMini(); scheduleSave(); refreshPreview(); };
      const pickB = boardSlot.querySelector('.js-r-pick');
      if (pickB) pickB.onclick = async () => {
        const picked = await window.reviewApi.pickImage();
        if (!picked) return;
        cfg.visual.imagePath = picked.path; mediaCache.set(slotId, { url: picked.url, loading: false });
        activeSlideId = slideId; refreshMini(); scheduleSave(); refreshPreview();
      };
      const pasteB = boardSlot.querySelector('.js-r-paste');
      if (pasteB) pasteB.onclick = doPaste;
    };
    const refreshMini = () => { boardSlot.innerHTML = renderMiniVisual(); bindMini(); };
    bindMini();

    box.querySelector('.js-stg-h').oninput = (e) => {
      if (!draft.headings) draft.headings = {};
      const val = e.target.value;
      if (val === defStageH) delete draft.headings[hKey];
      else draft.headings[hKey] = val;
      activeSlideId = slideId;
      scheduleSave();
      refreshPreview();
    };
    box.querySelector('.js-rsel').onchange = (e) => onRoundChange(Number(e.target.value) || null);
    box.querySelector('.js-r-qpaste').onclick = doPaste;
    box.querySelector('.js-r-pv').onclick = () => jumpToSlide(slideId);
    if (removable) box.querySelector('.js-r-del').onclick = onRemove;
    for (const b of box.querySelectorAll('.js-r-vmode [data-vmode]')) {
      b.onclick = async () => {
        const nextMode = b.dataset.vmode;
        if (nextMode === 'image' && !cfg.visual.imagePath) {
          const picked = await window.reviewApi.pickImage();
          if (picked) { cfg.visual.imagePath = picked.path; mediaCache.set(slotId, { url: picked.url, loading: false }); }
        }
        cfg.visual.mode = nextMode;
        if (nextMode === 'video' && cfg.visual.absMs == null) cfg.visual.absMs = clampVideoAbsMs(review, defaultRoundAbsMs(review, rd, 'battle10'));
        activeSlideId = slideId; renderP6ToP8Stages(); scheduleSave(); await hydrateSlotMedia(slotId, cfg.visual, refreshMini);
      };
    }
    box.querySelector('.ed-r-note').oninput = (e) => { onNoteChange(e.target.value); activeSlideId = slideId; scheduleSave(); refreshPreview(); };
    host.appendChild(box);
  }

  function renderP6ToP8Stages() {
    const host = $('stages-editor');
    host.innerHTML = '';
    const defs = [
      { key: 'early', hKey: 'stageEarly', badge: 'P6 前期', cls: 'good', slideId: 'stage-early' },
      { key: 'mid',   hKey: 'stageMid',   badge: 'P7 中期', cls: 'blue', slideId: 'stage-mid' },
      { key: 'late',  hKey: 'stageLate',  badge: 'P8 后期', cls: 'gold', slideId: 'stage-late' },
    ];
    for (const d of defs) {
      const stg = draft.stages[d.key];
      renderStageCard(host, {
        badge: d.badge, hKey: d.hKey, badgeCls: d.cls, slideId: d.slideId, roundNo: stg.round, noteValue: stg.note || '',
        onRoundChange: (rNo) => {
          stg.round = rNo;
          if (rNo != null) draft.pages[d.key] = true;
          activeSlideId = d.slideId;
          renderOverview(); renderP6ToP8Stages(); scheduleSave();
          if (rNo != null && draft.rounds[rNo]?.visual?.mode !== 'board') void hydrateSlotMedia(`r${rNo}`, draft.rounds[rNo].visual, renderP6ToP8Stages);
          else refreshPreview();
        },
        onNoteChange: (val) => { stg.note = val; },
      });
    }

    const used = new Set([draft.stages.early.round, draft.stages.mid.round, draft.stages.late.round, ...(draft.extraRounds || [])]);
    const avail = review.rounds.filter((r) => !used.has(r.round));
    $('sel-extra-round').innerHTML = avail.length
      ? avail.map((r) => `<option value="${r.round}">R${r.round}${r.summary.enemyTypeName ? ` · ${r.summary.enemyTypeName}` : r.summary.bossName ? ` · ${r.summary.bossName}` : ''}</option>`).join('')
      : '<option value="">无更多回合</option>';

    const extraHost = $('extra-rounds-editor');
    extraHost.innerHTML = '';
    (draft.extraRounds || []).forEach((rNo, idx) => {
      const cfg = draft.rounds[rNo] || { note: '' };
      renderStageCard(extraHost, {
        badge: `增补 R${rNo}`, badgeCls: '', slideId: `r${rNo}`, roundNo: rNo, allowBoss: true, removable: true, noteValue: cfg.note || '',
        onRoundChange: (nextNo) => { if (nextNo == null) return; draft.extraRounds[idx] = nextNo; renderP6ToP8Stages(); scheduleSave(); refreshPreview(); },
        onNoteChange: (val) => { if (draft.rounds[rNo]) draft.rounds[rNo].note = val; },
        onRemove: () => { draft.extraRounds.splice(idx, 1); renderP6ToP8Stages(); scheduleSave(); refreshPreview(); },
      });
    });

    const summaryStr = defs.map((d) => draft.stages[d.key].round ? `R${draft.stages[d.key].round}` : '—').join(' / ');
    $('stages-sum-desc').textContent = `当前代表回合：${summaryStr}${draft.extraRounds.length ? ` (+${draft.extraRounds.length})` : ''}`;
  }

  function renderP9Boss() {
    const bossRounds = review.rounds.filter((r) => r.isBoss);
    const list = bossRounds.length ? bossRounds : review.rounds.slice(-2);
    const sel = $('sel-boss-round');
    sel.innerHTML = list.map((r) => `<option value="${r.round}"${r.round === draft.bossRound ? ' selected' : ''}>R${r.round} · ${R.esc(r.summary.bossName || 'Boss')}</option>`).join('');
    const focusRd = review.rounds.find((r) => r.round === draft.bossRound) || list.at(-1);
    $('boss-sum-desc').textContent = focusRd ? `R${focusRd.round} 主图（含顶部层数）+ 右侧播报特写` : '暂无 Boss 回合';
    $('in-boss-note').value = draft.bossNote || '';
    renderVisualCtrl($('boss-visual-ctrl'), 'boss', draft.bossVisual, focusRd, { slideId: 'boss', boardLabel: '双人全图棋盘' });
    renderBossBroadcastCtrl($('boss-broadcast-ctrl'), focusRd);
  }

  function renderP10Tips() {
    const host = $('tips-list');
    host.innerHTML = '';
    (draft.tips || []).forEach((tip, idx) => {
      const row = document.createElement('div');
      row.className = 'ed-tip-row';
      row.innerHTML =
        `<input type="text" class="js-tag" list="tip-tag-presets" value="${R.esc(tip.tag || '')}" placeholder="子标题（可空）" />` +
        `<textarea class="js-txt" rows="2" placeholder="写一条实战注意要点（支持 **高亮**）…">${R.esc(tip.text)}</textarea>` +
        `<button type="button" class="st-btn mini danger js-del">×</button>`;
      row.querySelector('.js-tag').oninput = (e) => { tip.tag = e.target.value; activeSlideId = 'tips'; scheduleSave(); refreshPreview(); };
      row.querySelector('.js-txt').oninput = (e) => { tip.text = e.target.value; activeSlideId = 'tips'; scheduleSave(); refreshPreview(); };
      row.querySelector('.js-del').onclick = () => { draft.tips.splice(idx, 1); activeSlideId = 'tips'; renderP10Tips(); scheduleSave(); refreshPreview(); };
      host.appendChild(row);
    });
    $('in-closing-cta').value = draft.closingCta || '';
  }

  function syncRightTab() {
    for (const b of $('pv-tabs').children) b.classList.toggle('on', b.dataset.tab === rightTab);
    $('pv-slides-pane').hidden = rightTab !== 'slides';
    $('pv-md-pane').hidden = rightTab !== 'markdown';
    if (rightTab === 'slides') fitPreviewScale();
  }

  function showBanner(msg, isErr = false, dir = '') {
    lastExportDir = dir;
    const b = $('export-banner');
    b.className = 'st-banner' + (isErr ? ' err' : '');
    $('export-banner-msg').textContent = msg;
    $('btn-open-dir').hidden = !dir;
    b.hidden = false;
  }

  async function ensureAllActiveMediaReady() {
    if (!review || !draft) return;
    const tasks = [];
    const queue = (slotId, visual) => {
      if (!visual || visual.mode === 'board' || visual.mode === 'same') return;
      if (visual.mode === 'image' && !visual.imagePath) return;
      if (!mediaCache.get(slotId)?.url) tasks.push(hydrateSlotMedia(slotId, visual));
    };
    if (draft.pages.cover !== false) queue('cover', draft.coverVisual);
    if (draft.pages.proof !== false) {
      for (const s of draft.proof.shots || []) if (s.enabled) queue(s.id, s);
      if (draft.proof.recordSource === 'image' && draft.proof.recordImagePath) {
        queue('proofRecordImg', { mode: 'image', imagePath: draft.proof.recordImagePath });
      }
      if (draft.proof.curveSource === 'image' && draft.proof.curveImagePath) {
        queue('proofCurveImg', { mode: 'image', imagePath: draft.proof.curveImagePath });
      }
    }
    const stageRounds = [
      draft.pages.early !== false ? draft.stages.early.round : null,
      draft.pages.mid !== false ? draft.stages.mid.round : null,
      draft.pages.late !== false ? draft.stages.late.round : null,
      ...(draft.extraRounds || []),
    ].filter((r) => r != null);
    for (const rNo of new Set(stageRounds)) queue(`r${rNo}`, draft.rounds[rNo]?.visual);
    if (draft.pages.boss !== false) {
      queue('boss', draft.bossVisual);
      if (draft.bossBroadcastVisual?.mode === 'same' && draft.bossVisual?.mode === 'board' && canUseVideo()) {
        const bRd = review.rounds.find((r) => r.round === draft.bossRound) || review.rounds.at(-1);
        if (bRd && !mediaCache.get('bossBroadcast')?.url) {
          const fallbackAbs = clampVideoAbsMs(review, defaultRoundAbsMs(review, bRd, 'late'));
          draft.bossBroadcastVisual.absMs = fallbackAbs;
          tasks.push(hydrateSlotMedia('bossBroadcast', { mode: 'video', absMs: fallbackAbs }));
        }
      } else {
        queue('bossBroadcast', draft.bossBroadcastVisual);
      }
    }
    if (tasks.length) await Promise.all(tasks);
  }

  async function doExport(pickDir = false) {
    if (!review || !draft || !slides.length) return;
    const generation = loadGeneration;
    let outDir;
    if (pickDir) { outDir = await window.reviewApi.pickExportDir(); if (!outDir) return; }
    if (generation !== loadGeneration) return;
    const btn = $('btn-export'), btnDir = $('btn-export-dir');
    btn.disabled = true; btnDir.disabled = true;
    btn.textContent = '正在渲染 1080×1440 套图…';
    try {
      await ensureAllActiveMediaReady();
      if (generation !== loadGeneration) return;
      const latestSlides = R.buildSlides(review, draft, terrainCache, routeData, mediaCache, { historyStats, sklandStatus });
      const res = await window.reviewApi.exportGuide({
        recordName: review.meta.name,
        markdown: currentMarkdownText(),
        xhsText: currentXhsText(),
        plan: R.buildGuidePlan(review, draft, latestSlides),
        cards: latestSlides.map((s) => ({ filename: s.filename, html: s.html })),
        ...(outDir ? { outDir } : {}),
      });
      if (generation === loadGeneration) showBanner(`已导出 ${res.cardCount} 张 1080×1440 PNG + 小红书文案.txt + 攻略文案.md → ${res.outDir}`, false, res.outDir);
    } catch (e) {
      if (generation === loadGeneration) showBanner(`导出失败：${e?.message || e}`, true);
    } finally {
      if (generation !== loadGeneration) return;
      btn.disabled = false; btnDir.disabled = false;
      btn.textContent = `⬇ 导出套图 (${slides.length}张)`;
    }
  }

  async function loadRecord(file) {
    if (file && file === selectedFile) return;
    void flushSave();
    const generation = ++loadGeneration;
    selectedFile = file;
    review = draft = null;
    slides = [];
    $('rec-select').value = file;
    $('st-match-meta').textContent = file ? '读取中…' : '暂无本地对局';
    $('save-status').textContent = '';
    $('btn-export').disabled = $('btn-export-dir').disabled = $('btn-copy-md').disabled = true;
    $('btn-export').textContent = '导出套图';
    document.querySelector('.st-right').style.visibility = 'hidden';
    $('st-loading').hidden = false;
    $('st-loading').textContent = '正在解析对局结构、升本阵容与历史数据…';
    $('editor-root').hidden = true;
    $('export-banner').hidden = true;
    mdCustom = false; xhsCustom = false;
    mediaCache.clear(); slotReqSeq.clear();
    videoMeta = null; historyStats = null;
    if (!file) {
      $('st-loading').textContent = '本地还没有记录。请先使用实时伴侣记录一局，再来制作攻略。';
      return;
    }
    try {
      if (!routeData) routeData = await window.reviewApi.routeData().catch(() => null);
      const rev = await window.reviewApi.analyze(file);
      if (generation !== loadGeneration) return;
      const [vm, saved, skStat, hStat] = await Promise.all([
        window.reviewApi.videoMeta(rev.meta.videoFile).catch(() => null),
        window.reviewApi.loadDraft(rev.meta.name).catch(() => null),
        window.reviewApi.sklandStatus().catch(() => null),
        window.reviewApi.historyStats(file).catch(() => null),
      ]);
      if (generation !== loadGeneration) return;
      if (rev.meta.mapId) await preloadTerrains(rev.meta.mapId);
      if (generation !== loadGeneration) return;
      review = rev;
      videoMeta = vm; sklandStatus = skStat; historyStats = hStat;
      draft = mergeDraft(buildDefaultDraft(rev), saved);
      if (draft.customMarkdown) mdCustom = true;
      if (draft.customXhsText) xhsCustom = true;

      const m = rev.meta;
      const strat = rev.strategy?.band ? ` · ${rev.strategy.band}` : '';
      const roundLabel = m.cleared
        ? (m.secretFailed ? `R${m.maxRound} 通关（隐秘未通过）` : `R${m.maxRound} 通关`)
        : `R${m.maxRound}`;
      $('st-match-meta').textContent = `${m.modeName}${m.mapCode ? ` ${m.mapCode}` : ''}${strat} · ${roundLabel} · ${R.fmtClock(m.durationMs)}`;
      $('save-status').textContent = saved ? '已载入上次草稿' : '就绪';
      if ($('rec-select').value !== file) $('rec-select').value = file;
      $('btn-copy-md').disabled = false;
      document.querySelector('.st-right').style.visibility = '';
      $('st-left').scrollTop = 0;

      $('st-loading').hidden = true;
      $('editor-root').hidden = false;
      renderOverview();
      renderP1Cover();
      renderP2Proof();
      renderP3Strategy();
      renderP4Operators();
      renderP5SubBonds();
      renderP6ToP8Stages();
      renderP9Boss();
      renderP10Tips();
      activeSlideId = 'cover';
      refreshPreview();

      void ensureAllActiveMediaReady().then(() => {
        if (generation !== loadGeneration) return;
        renderP1Cover(); renderP2Proof(); renderP6ToP8Stages(); renderP9Boss(); refreshPreview();
      });
    } catch (e) {
      if (generation !== loadGeneration) return;
      selectedFile = '';
      $('st-match-meta').textContent = '无法读取记录';
      $('editor-root').hidden = true;
      document.querySelector('.st-right').style.visibility = 'hidden';
      $('btn-export').disabled = $('btn-export-dir').disabled = $('btn-copy-md').disabled = true;
      $('st-loading').hidden = false;
      $('st-loading').textContent = `解析失败：${e?.message || e}`;
    }
  }

  // ==================== 事件绑定 ====================
  $('rec-select').onchange = () => void loadRecord($('rec-select').value);
  $('sel-theme').onchange = () => { draft.themeKey = $('sel-theme').value; scheduleSave(); refreshPreview(); };
  $('chk-routes').onchange = () => { draft.showRoutes = $('chk-routes').checked; scheduleSave(); renderP6ToP8Stages(); refreshPreview(); };
  $('chk-compact').onchange = () => { draft.compactMerge = $('chk-compact').checked; scheduleSave(); refreshPreview(); };
  $('chk-strat-desc').onchange = () => { draft.showOfficialStrategyDesc = $('chk-strat-desc').checked; activeSlideId = 'strategy'; scheduleSave(); refreshPreview(); };
  $('chk-op-traits').onchange = () => { draft.showOfficialTraits = $('chk-op-traits').checked; activeSlideId = 'operators'; scheduleSave(); refreshPreview(); };
  $('chk-bond-desc').onchange = () => { draft.showBondDesc = $('chk-bond-desc').checked; activeSlideId = 'subBonds'; scheduleSave(); refreshPreview(); };

  for (const inp of document.querySelectorAll('[data-hinput]')) {
    inp.oninput = () => {
      if (!draft) return;
      if (!draft.headings) draft.headings = {};
      const key = inp.dataset.hinput;
      const def = defaultHeadingForKey(key);
      if (inp.value === def) delete draft.headings[key];
      else draft.headings[key] = inp.value;
      if (inp.dataset.slide) activeSlideId = inp.dataset.slide;
      scheduleSave();
      refreshPreview();
    };
  }

  for (const btn of document.querySelectorAll('.js-jump')) {
    btn.onclick = (e) => { e.preventDefault(); e.stopPropagation(); jumpToSlide(btn.dataset.jump); };
  }

  $('in-title').oninput = () => { draft.title = $('in-title').value; activeSlideId = 'cover'; scheduleSave(); refreshPreview(); };
  $('in-subtitle').oninput = () => { draft.subtitle = $('in-subtitle').value; activeSlideId = 'cover'; scheduleSave(); refreshPreview(); };
  if ($('cover-focus-seg')) {
    for (const b of $('cover-focus-seg').children) {
      b.onclick = () => {
        draft.coverFocus = b.dataset.cf;
        activeSlideId = 'cover';
        renderP1Cover();
        scheduleSave();
        refreshPreview();
      };
    }
  }

  // P2
  for (const b of $('proof-rec-src').children) b.onclick = () => { draft.proof.recordSource = b.dataset.src; activeSlideId = 'proof'; renderP2Proof(); scheduleSave(); refreshPreview(); };
  for (const b of $('proof-curve-src').children) b.onclick = () => { draft.proof.curveSource = b.dataset.src; activeSlideId = 'proof'; renderP2Proof(); scheduleSave(); refreshPreview(); };
  for (const b of $('proof-chart-data-src').children) b.onclick = () => { draft.proof.chartDataSource = b.dataset.dsrc; activeSlideId = 'proof'; renderP2Proof(); scheduleSave(); refreshPreview(); };
  for (const b of $('proof-chart-filter').children) b.onclick = () => { draft.proof.chartFilter = b.dataset.flt; activeSlideId = 'proof'; renderP2Proof(); scheduleSave(); refreshPreview(); };

  $('btn-paste-rec').onclick = async () => {
    const saved = await pasteClipboardToSlot('proofRecordImg');
    if (!saved) return;
    draft.proof.recordSource = 'image'; draft.proof.recordImagePath = saved.path;
    activeSlideId = 'proof'; renderP2Proof(); scheduleSave(); refreshPreview();
  };
  $('btn-pick-rec').onclick = async () => {
    const picked = await window.reviewApi.pickImage();
    if (!picked) return;
    draft.proof.recordSource = 'image'; draft.proof.recordImagePath = picked.path;
    mediaCache.set('proofRecordImg', { url: picked.url, loading: false });
    activeSlideId = 'proof'; renderP2Proof(); scheduleSave(); refreshPreview();
  };
  $('btn-paste-curve').onclick = async () => {
    const saved = await pasteClipboardToSlot('proofCurveImg');
    if (!saved) return;
    draft.proof.curveSource = 'image'; draft.proof.curveImagePath = saved.path;
    activeSlideId = 'proof'; renderP2Proof(); scheduleSave(); refreshPreview();
  };
  $('btn-pick-curve').onclick = async () => {
    const picked = await window.reviewApi.pickImage();
    if (!picked) return;
    draft.proof.curveSource = 'image'; draft.proof.curveImagePath = picked.path;
    mediaCache.set('proofCurveImg', { url: picked.url, loading: false });
    activeSlideId = 'proof'; renderP2Proof(); scheduleSave(); refreshPreview();
  };
  $('in-proof-note').oninput = () => { draft.proof.note = $('in-proof-note').value; activeSlideId = 'proof'; scheduleSave(); refreshPreview(); };

  // 森空岛
  $('btn-skland-toggle').onclick = () => { $('skland-form').hidden = !$('skland-form').hidden; $('skland-msg').textContent = ''; };
  $('btn-skland-save').onclick = async () => {
    const cred = $('in-skland-cred').value.trim(), uid = $('in-skland-uid').value.trim();
    if (!cred) { $('skland-msg').textContent = '请粘贴 cred'; return; }
    $('skland-msg').textContent = '校验并同步中…';
    $('btn-skland-save').disabled = true;
    try {
      sklandStatus = await window.reviewApi.sklandSaveAuth(cred, uid);
      const summary = await window.reviewApi.sklandFetch('');
      sklandStatus = { ...sklandStatus, cached: summary };
      $('in-skland-cred').value = ''; $('skland-form').hidden = true;
      activeSlideId = 'proof'; renderP2Proof(); scheduleSave(); refreshPreview();
    } catch (e) { $('skland-msg').textContent = e?.message || String(e); }
    finally { $('btn-skland-save').disabled = false; }
  };
  $('btn-skland-fetch').onclick = async () => {
    $('btn-skland-fetch').disabled = true; $('btn-skland-fetch').textContent = '同步中…';
    try {
      const summary = await window.reviewApi.sklandFetch('');
      sklandStatus = { ...(sklandStatus || {}), configured: true, cached: summary };
      activeSlideId = 'proof'; renderP2Proof(); refreshPreview();
    } catch (e) { showBanner(`同步森空岛失败：${e?.message || e}`, true); }
    finally { $('btn-skland-fetch').disabled = false; $('btn-skland-fetch').textContent = '↻ 同步官方战绩'; }
  };
  $('btn-skland-clear').onclick = async () => {
    sklandStatus = await window.reviewApi.sklandClearAuth();
    $('in-skland-cred').value = ''; $('in-skland-uid').value = ''; $('skland-msg').textContent = '已清除';
    renderP2Proof(); refreshPreview();
  };

  // P3
  $('in-strategy-note').oninput = () => { draft.strategyNote = $('in-strategy-note').value; activeSlideId = 'strategy'; scheduleSave(); refreshPreview(); };
  $('btn-add-upgrade').onclick = () => {
    const last = draft.upgradeSteps.at(-1);
    const nextR = Math.min(review.meta.maxRound || 15, (last?.round ?? 1) + 3);
    const rd = review.rounds.find((r) => r.round === nextR);
    draft.upgradeSteps.push({ round: nextR, term: rd?.summary?.term ?? Math.min(6, (last?.term ?? 1) + 1), note: '' });
    activeSlideId = 'strategy'; renderP3Strategy(); scheduleSave(); refreshPreview();
  };
  $('btn-reset-upgrade').onclick = () => {
    draft.upgradeSteps = (review.upgradeSteps || []).map((u) => ({ round: u.round, term: u.term, note: '' }));
    activeSlideId = 'strategy'; renderP3Strategy(); scheduleSave(); refreshPreview();
  };

  // P4
  $('btn-add-op-group').onclick = () => {
    if (!Array.isArray(draft.opGroups)) draft.opGroups = R.resolveOpGroups(draft);
    draft.opGroups.push({
      id: `grp-${Date.now().toString(36)}`,
      title: `分组 ${draft.opGroups.length + 1}`,
      mode: 'cluster',
    });
    activeSlideId = 'operators'; scheduleSave(); renderP4Operators(); refreshPreview();
  };
  $('btn-ops-final').onclick = () => {
    let n = 0;
    for (const [k, c] of Object.entries(draft.operators)) { if (c) c.checked = false; }
    for (const op of review.operators) {
      const ok = Boolean(op.inFinalBoard) && n < 6;
      if (draft.operators[op.name]) { draft.operators[op.name].checked = ok; draft.operators[op.name].order = n; }
      if (ok) n++;
    }
    activeSlideId = 'operators'; scheduleSave(); renderP4Operators(); refreshPreview();
  };
  $('btn-ops-all-final').onclick = () => {
    let n = 0;
    for (const [k, c] of Object.entries(draft.operators)) { if (c) c.checked = false; }
    for (const op of review.operators) {
      const ok = Boolean(op.inFinalBoard);
      if (draft.operators[op.name]) { draft.operators[op.name].checked = ok; if (ok) draft.operators[op.name].order = n++; }
    }
    activeSlideId = 'operators'; scheduleSave(); renderP4Operators(); refreshPreview();
  };
  $('btn-ops-clear').onclick = () => {
    for (const c of Object.values(draft.operators)) { if (c) c.checked = false; }
    activeSlideId = 'operators'; scheduleSave(); renderP4Operators(); refreshPreview();
  };
  $('btn-add-extra-op').onclick = () => {
    const nm = $('sel-extra-op')?.value;
    if (!nm) return;
    if (!Array.isArray(draft.extraOperators)) draft.extraOperators = [];
    if (!draft.extraOperators.includes(nm)) draft.extraOperators.push(nm);
    const cat = (review.operatorCatalog || []).find((o) => o.name === nm);
    const checkedCount = Object.values(draft.operators).filter((c) => c?.checked).length;
    const defaultGrp = (cat?.tier || 0) >= 5 ? (draft.opGroups?.[0]?.id || 'grp-1') : (draft.opGroups?.[1]?.id || draft.opGroups?.[0]?.id || 'grp-1');
    draft.operators[nm] = {
      checked: true,
      groupId: defaultGrp,
      order: checkedCount,
      elite: true,
      equips: [],
      role: (cat?.tier || 0) >= 5 ? '高费主力' : '成型组件',
      traitMode: 'elite',
      traitText: '',
      note: '',
    };
    activeSlideId = 'operators'; scheduleSave(); renderP4Operators(); refreshPreview();
  };

  // P5
  $('btn-add-bond').onclick = () => {
    const id = $('sel-add-bond').value; if (!id) return;
    const def = (review.covenantCatalog || []).find((c) => c.id === id); if (!def) return;
    const played = def.members.filter((m) => m.played).slice(0, 4).map((m) => m.name);
    draft.subBonds.push({ id, enabled: true, ops: played.length >= 2 ? played : [...new Set([...played, ...def.members.slice(0, 3).map((m) => m.name)])].slice(0, 4), note: '' });
    activeSlideId = 'subBonds'; renderP5SubBonds(); scheduleSave(); refreshPreview();
  };
  $('btn-reset-bonds').onclick = () => { draft.subBonds = defaultSubBonds(review); activeSlideId = 'subBonds'; renderP5SubBonds(); scheduleSave(); refreshPreview(); };
  $('in-subbond-note').oninput = () => { draft.subBondNote = $('in-subbond-note').value; activeSlideId = 'subBonds'; scheduleSave(); refreshPreview(); };

  // P6–P8
  $('btn-add-extra-round').onclick = () => {
    const rNo = Number($('sel-extra-round').value);
    if (!rNo || draft.extraRounds.includes(rNo)) return;
    draft.extraRounds.push(rNo);
    activeSlideId = `r${rNo}`; renderP6ToP8Stages(); scheduleSave();
    if (draft.rounds[rNo]?.visual?.mode !== 'board') void hydrateSlotMedia(`r${rNo}`, draft.rounds[rNo].visual, renderP6ToP8Stages);
    else refreshPreview();
  };

  // P9
  $('sel-boss-round').onchange = () => {
    const prevDefMain = defaultHeadingForKey('bossMain');
    const prevDefRank = defaultHeadingForKey('bossRank');
    draft.bossRound = Number($('sel-boss-round').value) || null;
    if (draft.headings) {
      if (draft.headings.bossMain === prevDefMain) delete draft.headings.bossMain;
      if (draft.headings.bossRank === prevDefRank) delete draft.headings.bossRank;
    }
    const rd = review.rounds.find((r) => r.round === draft.bossRound);
    if (rd) {
      const nextAbs = clampVideoAbsMs(review, defaultRoundAbsMs(review, rd, 'late'));
      if (draft.bossVisual.mode === 'video') {
        draft.bossVisual.absMs = nextAbs;
        void hydrateSlotMedia('boss', draft.bossVisual, renderP9Boss);
      }
      if (!draft.bossBroadcastVisual) {
        draft.bossBroadcastVisual = { mode: 'same', absMs: nextAbs, imagePath: '' };
      } else {
        draft.bossBroadcastVisual.absMs = nextAbs;
        if (draft.bossBroadcastVisual.mode === 'image' && canUseVideo()) {
          draft.bossBroadcastVisual.mode = 'same';
        }
      }
      if (draft.bossBroadcastVisual.mode === 'video') {
        void hydrateSlotMedia('bossBroadcast', draft.bossBroadcastVisual, renderP9Boss);
      } else if (draft.bossBroadcastVisual.mode === 'same' && draft.bossVisual.mode === 'board' && canUseVideo()) {
        void hydrateSlotMedia('bossBroadcast', { mode: 'video', absMs: nextAbs }, renderP9Boss);
      } else {
        mediaCache.delete('bossBroadcast');
      }
    }
    activeSlideId = 'boss';
    renderP1Cover();
    renderP9Boss();
    scheduleSave();
    refreshPreview();
  };
  $('in-boss-note').oninput = () => { draft.bossNote = $('in-boss-note').value; activeSlideId = 'boss'; scheduleSave(); refreshPreview(); };

  // P10
  $('btn-add-tip').onclick = () => { draft.tips.push({ id: `tip-${Date.now()}`, tag: '避坑', text: '' }); activeSlideId = 'tips'; renderP10Tips(); scheduleSave(); refreshPreview(); };
  $('btn-reset-tips').onclick = () => { draft.tips = (review.suggestedTips || []).map((t, i) => ({ id: `tip-${i + 1}`, tag: t.tag, text: t.text })); activeSlideId = 'tips'; renderP10Tips(); scheduleSave(); refreshPreview(); };
  $('btn-clear-tips').onclick = () => { draft.tips = []; activeSlideId = 'tips'; renderP10Tips(); scheduleSave(); refreshPreview(); };
  $('in-closing-cta').oninput = () => { draft.closingCta = $('in-closing-cta').value; activeSlideId = 'tips'; scheduleSave(); refreshPreview(); };

  // 全局 Ctrl+V 粘贴截图到当前预览页
  window.addEventListener('paste', async (e) => {
    const tag = e.target?.tagName;
    if (tag === 'INPUT' || tag === 'TEXTAREA') return;
    const imgItem = [...(e.clipboardData?.items || [])].find((it) => it.type.startsWith('image/'));
    if (!imgItem || !review || !draft) return;
    e.preventDefault();
    const blob = imgItem.getAsFile();
    const dataUrl = await new Promise((resolve) => {
      const fr = new FileReader();
      fr.onload = () => resolve(typeof fr.result === 'string' ? fr.result : '');
      fr.onerror = () => resolve('');
      fr.readAsDataURL(blob);
    });
    if (activeSlideId === 'cover') {
      const saved = await pasteClipboardToSlot('cover', dataUrl);
      if (saved) { draft.coverVisual.mode = 'image'; draft.coverVisual.imagePath = saved.path; renderP1Cover(); scheduleSave(); refreshPreview(); }
    } else if (activeSlideId === 'proof') {
      const saved = await pasteClipboardToSlot('proofRecordImg', dataUrl);
      if (saved) { draft.proof.recordSource = 'image'; draft.proof.recordImagePath = saved.path; renderP2Proof(); scheduleSave(); refreshPreview(); }
    } else if (activeSlideId === 'boss') {
      const saved = await pasteClipboardToSlot('boss', dataUrl);
      if (saved) { draft.bossVisual.mode = 'image'; draft.bossVisual.imagePath = saved.path; renderP9Boss(); scheduleSave(); refreshPreview(); }
    } else if (activeSlideId.startsWith('stage-') || /^r\d+$/.test(activeSlideId)) {
      const curSlide = slides.find((s) => s.id === activeSlideId);
      const rNo = curSlide?.rd?.round;
      if (rNo != null && draft.rounds[rNo]) {
        const saved = await pasteClipboardToSlot(`r${rNo}`, dataUrl);
        if (saved) { draft.rounds[rNo].visual.mode = 'image'; draft.rounds[rNo].visual.imagePath = saved.path; renderP6ToP8Stages(); scheduleSave(); refreshPreview(); }
      }
    }
  });

  // 右栏导航与文案
  for (const b of $('pv-tabs').children) b.onclick = () => { rightTab = b.dataset.tab; syncRightTab(); };
  $('pv-prev').onclick = () => { const i = slides.findIndex((s) => s.id === activeSlideId); if (i > 0) { activeSlideId = slides[i - 1].id; refreshPreview(); } };
  $('pv-next').onclick = () => { const i = slides.findIndex((s) => s.id === activeSlideId); if (i >= 0 && i < slides.length - 1) { activeSlideId = slides[i + 1].id; refreshPreview(); } };
  for (const b of $('copy-mode-tabs').children) b.onclick = () => { copyMode = b.dataset.mode; syncCopyPane(); };
  $('md-editor').oninput = () => {
    if (copyMode === 'xhs') { xhsCustom = true; draft.customXhsText = $('md-editor').value; }
    else { mdCustom = true; draft.customMarkdown = $('md-editor').value; }
    scheduleSave();
  };
  $('btn-md-reset').onclick = () => {
    if (copyMode === 'xhs') { xhsCustom = false; draft.customXhsText = ''; }
    else { mdCustom = false; draft.customMarkdown = ''; }
    syncCopyPane(); scheduleSave();
  };
  $('btn-copy-md').onclick = async () => {
    if (!review || !draft) return;
    const isXhs = copyMode === 'xhs';
    try {
      await navigator.clipboard.writeText(isXhs ? currentXhsText() : currentMarkdownText());
      const btn = $('btn-copy-md');
      btn.textContent = isXhs ? '✓ 已复制纯文本' : '✓ 已复制 MD';
      setTimeout(() => { btn.textContent = '复制文案'; }, 1200);
    } catch { showBanner('复制失败，请切到「发帖文案」手动复制', true); }
  };
  $('btn-export').onclick = () => void doExport(false);
  $('btn-export-dir').onclick = () => void doExport(true);
  $('btn-open-dir').onclick = () => { if (lastExportDir) void window.reviewApi.openFolder(lastExportDir); };
  $('btn-close-banner').onclick = () => { $('export-banner').hidden = true; };

  document.addEventListener('keydown', (e) => {
    const tag = e.target?.tagName;
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;
    if (rightTab !== 'slides') return;
    if (e.key === 'ArrowLeft') $('pv-prev').click();
    else if (e.key === 'ArrowRight') $('pv-next').click();
  });

  // 由主界面传入真实记录。刷新列表时保留正在编辑的局，只有明确指定文件才切换。
  window.syncGuide = (records, requested) => {
    const select = $('rec-select');
    const options = records.map(r => {
      const option = new Option(r.name, r.file);
      if (r.duration != null && r.frames != null) option.title = R.fmtClock(r.duration) + ' · ' + r.frames + ' 帧';
      return option;
    });
    select.replaceChildren(...options);
    select.disabled = !records.length;
    const file = [requested, selectedFile].find(f => f && records.some(r => r.file === f)) || records[0]?.file || '';
    select.value = file;
    void loadRecord(file);
  };
})();
