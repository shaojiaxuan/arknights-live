/* v5 极简冷峻杂志风渲染器：
 * - 去伪英文仪表盘装饰、去条块底框、去抓包原始日志、去编辑器空占位框
 * - 参照恭喜雅雅/已读邮件：纯深色底直排中文 + 右侧悬浮干员簇/发光盟约圆章
 * - 自适应合页：填得少紧凑成 5-6 张高密度图，填得多自动展开为多页 */
(() => {
  const ASSET = (typeof window.reviewApi?.assetsBase === 'string' && window.reviewApi.assetsBase)
    || (typeof window.api?.assetsBase === 'string' && window.api.assetsBase)
    || '../assets';
  const TIER_C = ['#94a3b8', '#94a3b8', '#cbd5e1', '#34d399', '#38bdf8', '#facc15', '#fb923c'];
  const DIR_CLASS = ['up', 'right', 'down', 'left'];
  const DIR_ROT = [270, 0, 90, 180];
  const ROUTE_COLORS = { walk: '#ff6b35', fly: '#0ea5e9', boss: '#d946ef' };
  const FLY_PALETTE = ['#0284c7', '#0d9488', '#6366f1', '#0891b2'];
  const CARRY_ROLES = new Set(['核心输出', '精锐核心', '高费主力']);

  const FACTION_THEMES = {
    siracusaShip: { hex: '#f59e0b', rgb: '245, 158, 11', label: '叙拉古 · 琥珀橙' },
    iberiaShip:   { hex: '#38bdf8', rgb: '56, 189, 248', label: '伊比利亚 · 冰川蓝' },
    ursusShip:    { hex: '#2dd4bf', rgb: '45, 212, 191', label: '乌萨斯 · 寒霜青' },
    kazimierzShip:{ hex: '#fbbf24', rgb: '251, 191, 36', label: '卡西米尔 · 耀金' },
    lethaniaShip: { hex: '#eab308', rgb: '234, 179, 8',  label: '莱塔尼亚 · 暗金' },
    yanShip:      { hex: '#f87171', rgb: '248, 113, 113', label: '炎 · 朱红' },
    sargonShip:   { hex: '#fb923c', rgb: '251, 146, 60', label: '萨尔贡 · 砂金' },
    victoriaShip: { hex: '#f59e0b', rgb: '245, 158, 11', label: '维多利亚 · 皇金' },
    kjeragShip:   { hex: '#67e8f9', rgb: '103, 232, 249', label: '谢拉格 · 冰青' },
    egirShip:     { hex: '#60a5fa', rgb: '96, 165, 250', label: '阿戈尔 · 深海蓝' },
    default:      { hex: '#38bdf8', rgb: '56, 189, 248', label: '默认 · 战术蓝' },
  };

  const esc = (s) => String(s ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  const roman = (n) => ['', 'I', 'II', 'III', 'IV', 'V', 'VI'][n] || '';
  const fmtClock = (ms) => {
    const s = Math.max(0, Math.round((ms || 0) / 1000));
    return `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;
  };
  const fmtDmg = (n) => {
    if (n == null) return '待同步';
    if (n >= 1e6) return `${Math.round(n / 1e4)}万`;
    if (n >= 1e4) return `${(n / 1e4).toFixed(1).replace(/\.0$/, '')}万`;
    return n.toLocaleString();
  };
  const avatarUrl = (av) => `${ASSET}/operator-avatars/${encodeURIComponent(av)}.png`;
  const equipUrl = (name) => `${ASSET}/equipment-icons/${encodeURIComponent(name)}.png`;
  const enemyUrl = (id) => `${ASSET}/enemy-icons/${encodeURIComponent(id)}.png`;
  const bondUrl = (id) => `${ASSET}/covenant-icons/${encodeURIComponent(id)}.png`;

  const HEADING_DEFAULTS = {
    proofStrips: '实机盟约层数',
    proofRecord: '近期战绩记录',
    proofRecordImg: '官方战绩记录',
    proofChart: '多局同流派最终层数',
    proofChartImg: '多局叠层对比',
    strategyMain: '策略与总体思路',
    upgradeTimeline: '升本节点阵容',
    operatorsMain: '关键干员',
    operatorsCarry: '战力核心',
    operatorsSupport: '叠层与运营组件',
    subBondsMain: '外援与附属盟约',
    stagesCompact: '道中前 / 中 / 后期实机',
    stageEarly: '前期',
    stageMid: '中期',
    stageLate: '后期',
    stageSquad: '场上阵容与激活盟约',
    stageEnemies: '本波敌情',
    tipsMain: '实战注意要点',
  };

  function resolveHeading(draft, key, fallback) {
    const custom = draft?.headings?.[key];
    if (typeof custom === 'string') return custom.trim();
    return fallback ?? HEADING_DEFAULTS[key] ?? '';
  }

  function h1HTML(draft, key, fallback) {
    const txt = resolveHeading(draft, key, fallback);
    if (!txt) return '';
    return `<div class="e-h1"><span class="e-h1-t" data-hkey="${esc(key)}">${richTextHTML(txt)}</span></div>`;
  }

  function h2HTML(draft, key, fallback) {
    const txt = resolveHeading(draft, key, fallback);
    if (!txt) return '';
    return `<div class="e-h2"><span class="e-h2-t" data-hkey="${esc(key)}">${richTextHTML(txt)}</span></div>`;
  }

  function richTextHTML(raw) {
    return esc(String(raw ?? '')).replace(/\*\*([^*]+)\*\*/g, '<span class="k-hl">$1</span>');
  }

  function resolveTheme(review, draft) {
    const manual = draft?.themeKey;
    if (manual && manual !== 'auto' && FACTION_THEMES[manual]) return FACTION_THEMES[manual];
    const topFaction = (review?.bondSeries || []).find((b) => b.isFaction)
      || (review?.finalBonds || []).find((b) => b.active && FACTION_THEMES[b.id]);
    return (topFaction && FACTION_THEMES[topFaction.id]) || FACTION_THEMES.default;
  }

  function themeStyle(theme) {
    return `--a:${theme.hex};--a-rgb:${theme.rgb}`;
  }

  function footNoteHTML(review, rightText = '') {
    const strat = review.strategy?.band || '';
    const main = review.bondSeries?.[0]?.name || '';
    const left = ['卫戍协议', strat, main, review.meta.modeName].filter(Boolean).join(' · ');
    return `<footer class="e-foot"><span>${esc(left)}</span><span>${esc(rightText)}</span></footer>`;
  }

  function opSquareHTML(op, showEquips = false) {
    const c = TIER_C[op.tier] || TIER_C[0];
    const eqs = showEquips ? (op.equips || []).slice(0, 3) : [];
    const eqHtml = eqs.length
      ? `<span class="eq-dots">${eqs.map((e) => `<span class="eq-dot"><img src="${equipUrl(e)}" alt="" onerror="this.parentNode.remove()"></span>`).join('')}</span>`
      : '';
    const img = op.av
      ? `<img src="${avatarUrl(op.av)}" alt="" onerror="this.remove()">`
      : esc((op.name || '?').slice(0, 2));
    return `<span class="k-op-sq${op.elite ? ' elite' : ''}">${img}` +
      (op.tier ? `<i class="tier" style="--c:${c}">${roman(op.tier)}</i>` : '') +
      (op.elite ? '<b class="star">★</b>' : '') +
      eqHtml +
      `</span>`;
  }

  // ==================== 战术棋盘渲染 ====================
  function mirrorDir(dn) { return dn === 1 ? 3 : dn === 3 ? 1 : dn; }

  function dirBadgeHTML(dn, teammate = false) {
    if (dn == null || dn < 0 || dn > 3) return '';
    const fill = teammate ? '#22d3ee' : '#fde047';
    const rot = DIR_ROT[dn];
    return `<span class="g-dir ${DIR_CLASS[dn]}${teammate ? ' teammate' : ''}" aria-hidden="true">` +
      `<svg viewBox="0 0 20 20" width="100%" height="100%">` +
      `<g transform="rotate(${rot} 10 10)">` +
      `<path d="M4.5 2.6 L16.8 10 L4.5 17.4 L7.6 10 Z" fill="#0f172a" stroke="#ffffff" stroke-width="2.2" stroke-linejoin="round"/>` +
      `<path d="M5.6 4.4 L15.0 10 L5.6 15.6 L8.1 10 Z" fill="${fill}" stroke="#0f172a" stroke-width="1.3" stroke-linejoin="round"/>` +
      `</g></svg></span>`;
  }

  function unitInnerHTML(u, teammate = false) {
    const c = TIER_C[u.lv] || TIER_C[0];
    const eqs = (u.eqn || []).filter((n) => n && !n.startsWith('#')).slice(0, 3);
    const eqHtml = eqs.length
      ? `<div class="g-unit-eqs">${eqs.map((n) => `<span class="g-unit-eq"><img src="${equipUrl(n)}" alt="" onerror="this.parentNode.remove()"></span>`).join('')}</div>`
      : '';
    const hasDir = u.dn >= 0 && u.dn <= 3;
    const dirCls = hasDir ? ` dir-${DIR_CLASS[u.dn]}` : '';
    const dir = hasDir ? dirBadgeHTML(u.dn, teammate) : '';
    const img = u.av
      ? `<img src="${avatarUrl(u.av)}" alt="" onerror="this.remove()">`
      : `<span style="display:grid;place-items:center;width:100%;height:100%;color:#e2e8f0;font-size:10px;font-weight:700">${esc((u.n || '?').slice(0, 2))}</span>`;
    return `<div class="g-unit${u.star ? ' elite' : ''}${teammate ? ' teammate' : ''}${dirCls}">` +
      img +
      (u.lv ? `<i class="g-unit-tier" style="--c:${c}">${roman(u.lv)}</i>` : '') +
      (u.star ? '<b class="g-unit-star">★</b>' : '') +
      eqHtml +
      dir +
      `</div>`;
  }

  function buildDualUnits(st, isFullBoss) {
    const mySeat = st.mySeat ?? null;
    const players = Array.isArray(st.players) ? st.players : [];
    const units = new Map();
    const put = (list, seat, teammate, mirror) => {
      for (const u of list || []) {
        const y = mirror ? 20 - u.y : u.y;
        const dn = mirror ? mirrorDir(u.dn) : u.dn;
        units.set(`${u.x},${y}`, { unit: { ...u, y, dn }, teammate, seat });
      }
    };
    if (!isFullBoss) {
      put(st.board || [], mySeat, false, false);
      return { units, leftSeat: mySeat, rightSeat: null };
    }
    const groups = st.boss?.round === st.round ? (st.boss.groups || []) : [];
    const grp = groups.find((g) => g.seats.includes(mySeat)) || groups[0] || null;
    const leftSeat = grp?.seats?.[0] ?? mySeat;
    const rightSeat = grp?.seats?.length >= 2 ? grp.seats[1] : null;
    const getBoard = (seat) => {
      if (seat == null) return [];
      if (seat === mySeat) return st.board || [];
      return players.find((p) => p.seat === seat)?.board || [];
    };
    put(getBoard(leftSeat), leftSeat, leftSeat !== mySeat, false);
    if (rightSeat != null) put(getBoard(rightSeat), rightSeat, rightSeat !== mySeat, true);
    return { units, leftSeat, rightSeat };
  }

  function directionalChevrons(seg, shift, cell, color, halo, spacing = 3.1, scale = 1) {
    const out = [];
    const step = cell * spacing;
    const half = cell * 0.125 * scale;
    const back = cell * 0.11 * scale;
    let accum = step * 0.45;
    for (let i = 0; i < seg.length - 1; i++) {
      const x1 = seg[i][0] + shift[0], y1 = seg[i][1] + shift[1];
      const x2 = seg[i + 1][0] + shift[0], y2 = seg[i + 1][1] + shift[1];
      const dx = x2 - x1, dy = y2 - y1;
      const len = Math.hypot(dx, dy);
      if (len < cell * 0.4) continue;
      const ux = dx / len, uy = dy / len;
      const px = -uy, py = ux;
      let d = accum;
      while (d < len - cell * 0.35) {
        const cx = x1 + ux * d, cy = y1 + uy * d;
        const tipX = cx + ux * half, tipY = cy + uy * half;
        const lX = cx - ux * back + px * half * 0.82, lY = cy - uy * back + py * half * 0.82;
        const rX = cx - ux * back - px * half * 0.82, rY = cy - uy * back - py * half * 0.82;
        out.push(`<polygon points="${tipX.toFixed(1)},${tipY.toFixed(1)} ${lX.toFixed(1)},${lY.toFixed(1)} ${rX.toFixed(1)},${rY.toFixed(1)}" fill="${color}" stroke="${halo}" stroke-width="${(cell * 0.03 * scale).toFixed(2)}" stroke-linejoin="round"/>`);
        d += step;
      }
      accum = Math.max(cell * 0.45, d - len);
    }
    return out;
  }

  let svgCounter = 0;
  function buildRouteSVG(plan) {
    if (!plan || (!plan.routes.length && !plan.bossSpots.length)) return '';
    const uid = ++svgCounter;
    const cell = Math.min(plan.cellW, plan.cellH);
    const maxCount = Math.max(...plan.routes.map((r) => r.count || 0), 1);
    const multiFly = plan.summary.flyRoutes > 1;
    const routeColor = (rt) => rt.kind === 'fly'
      ? (multiFly ? FLY_PALETTE[rt.colorIdx % FLY_PALETTE.length] : ROUTE_COLORS.fly)
      : (ROUTE_COLORS[rt.kind] || ROUTE_COLORS.walk);

    const markerColors = new Map();
    for (const rt of plan.routes) {
      const c = routeColor(rt);
      if (!markerColors.has(c)) markerColors.set(c, `grt-${uid}-${markerColors.size}`);
    }
    const defs = `<defs>${[...markerColors.entries()].map(([color, id]) =>
      `<marker id="${id}" viewBox="0 0 10 10" refX="7.5" refY="5" markerWidth="${(cell * 0.26).toFixed(2)}" markerHeight="${(cell * 0.26).toFixed(2)}" markerUnits="userSpaceOnUse" orient="auto-start-reverse">` +
      `<path d="M0 1L10 5L0 9z" fill="${color}" stroke="rgba(15,23,42,.65)" stroke-width="1.2" stroke-linejoin="round"/></marker>`,
    ).join('')}</defs>`;

    const parts = [defs];
    for (const sm of plan.spawnMeta || []) {
      parts.push(`<circle cx="${sm.x.toFixed(1)}" cy="${sm.y.toFixed(1)}" r="${(cell * 0.19).toFixed(2)}" fill="rgba(239,68,68,.28)" stroke="#ef4444" stroke-width="${(cell * 0.045).toFixed(2)}"/>`);
    }
    for (const gm of plan.goalMeta || []) {
      parts.push(`<circle cx="${gm.x.toFixed(1)}" cy="${gm.y.toFixed(1)}" r="${(cell * 0.20).toFixed(2)}" fill="rgba(59,130,246,.22)" stroke="#60a5fa" stroke-width="${(cell * 0.045).toFixed(2)}"/>`);
    }
    for (const rt of plan.routes) {
      const color = routeColor(rt);
      const shift = rt.kind === 'boss' && rt.patrol ? [-0.11 * cell, 0.11 * cell] : [0, 0];
      const ratio = rt.count > 0 ? rt.count / maxCount : 0.5;
      const isFly = rt.kind === 'fly';
      const width = rt.kind === 'boss'
        ? cell * 0.072
        : isFly
          ? cell * (multiFly ? 0.046 + 0.018 * ratio : 0.056 + 0.022 * ratio)
          : cell * (0.056 + 0.032 * ratio);
      const halo = rt.kind === 'boss' ? 'rgba(28,12,42,.72)' : isFly ? 'rgba(15,23,42,.42)' : 'rgba(15,23,42,.52)';
      const cap = isFly ? 'butt' : 'round';
      const dash = isFly ? ` stroke-dasharray="${(cell * 0.22).toFixed(2)} ${(cell * 0.12).toFixed(2)}"` : '';
      const marker = rt.patrol ? '' : ` marker-end="url(#${markerColors.get(color)})"`;
      const opacity = plan.preview && rt.kind === 'walk' ? '0.72' : isFly && multiFly ? '0.84' : '0.94';
      for (const seg of rt.segments) {
        if (seg.length < 2) continue;
        const pts = seg.map(([x, y]) => `${(x + shift[0]).toFixed(1)},${(y + shift[1]).toFixed(1)}`).join(' ');
        parts.push(`<polyline points="${pts}" fill="none" stroke="${halo}" stroke-width="${(width + cell * 0.04).toFixed(2)}" stroke-linecap="${cap}" stroke-linejoin="round" opacity="${opacity}"${dash}/>`);
        parts.push(`<polyline points="${pts}" fill="none" stroke="${color}" stroke-width="${width.toFixed(2)}" stroke-linecap="${cap}" stroke-linejoin="round" opacity="${opacity}"${dash}${marker}/>`);
        if (rt.kind === 'boss' && rt.patrol) {
          parts.push(...directionalChevrons(seg, shift, cell, '#f5d0fe', halo, 3.1, 1));
          const sx = seg[0][0] + shift[0], sy = seg[0][1] + shift[1];
          const s = cell * 0.17;
          parts.push(`<rect x="${(sx - s).toFixed(1)}" y="${(sy - s).toFixed(1)}" width="${(s * 2).toFixed(1)}" height="${(s * 2).toFixed(1)}" transform="rotate(45 ${sx.toFixed(1)} ${sy.toFixed(1)})" fill="#d946ef" stroke="rgba(28,12,42,.82)" stroke-width="${(cell * 0.04).toFixed(2)}"/>`);
          parts.push(`<circle cx="${sx.toFixed(1)}" cy="${sy.toFixed(1)}" r="${(cell * 0.055).toFixed(2)}" fill="#ffffff"/>`);
        } else if (isFly) {
          parts.push(...directionalChevrons(seg, shift, cell, '#ffffff', color, 2.3, 0.78));
        }
      }
    }
    for (const [x, y] of plan.bossSpots || []) {
      const s = cell * 0.23;
      parts.push(`<rect x="${(x - s).toFixed(1)}" y="${(y - s).toFixed(1)}" width="${(s * 2).toFixed(1)}" height="${(s * 2).toFixed(1)}" transform="rotate(45 ${x.toFixed(1)} ${y.toFixed(1)})" fill="#d946ef" fill-opacity=".86" stroke="rgba(28,12,42,.8)" stroke-width="${(cell * 0.045).toFixed(2)}"/>`);
      parts.push(`<circle cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="${(cell * 0.07).toFixed(2)}" fill="#ffffff"/>`);
    }
    return `<svg class="g-route-svg" viewBox="0 0 ${plan.viewWidth} ${plan.viewHeight}" preserveAspectRatio="none">${parts.join('')}</svg>`;
  }

  function renderBoardHTML(st, terrainMap, routeData, opts = {}) {
    const isBossStage = window.Terrain?.stage(st) === 'boss';
    const isFullBoss = Boolean(opts.fullBoss && isBossStage);
    const showRoutes = opts.showRoutes !== false;
    const terrainKey = st.mapId && /^act3autochess_m\d{2}$/.test(st.mapId)
      ? `${st.mapId}:${isBossStage ? 'boss' : 'initial'}` : null;
    const terrain = terrainKey ? terrainMap?.get(terrainKey) : null;
    const display = buildDualUnits(st, isFullBoss);

    const sideTags = isFullBoss
      ? `<span class="g-side-tag left">${display.leftSeat === st.mySeat ? '我方' : '队友'} ${display.leftSeat ?? ''}P</span>` +
        (display.rightSeat != null
          ? `<span class="g-side-tag right${display.rightSeat === st.mySeat ? '' : ' mate'}">${display.rightSeat === st.mySeat ? '我方' : '队友'} ${display.rightSeat}P</span>`
          : `<span class="g-side-tag right">无搭档</span>`)
      : '';

    if (terrain?.bundle) {
      const view = window.Terrain.viewport(terrain.bundle, isFullBoss);
      const aspect = view.width / view.height;
      const plan = showRoutes && routeData
        ? window.Routes?.compute(routeData, st, terrain.bundle, view, { full: isFullBoss, activeSeat: st.mySeat })
        : null;
      const cellsHtml = view.cells.map((tile) => {
        const entry = display.units.get(`${tile.row},${tile.col}`);
        if (!entry) return '';
        const left = (tile.px - view.cellWidth / 2 - view.left) / view.width * 100;
        const top = (tile.py - view.cellHeight / 2 - view.top) / view.height * 100;
        const w = view.cellWidth / view.width * 100;
        const h = view.cellHeight / view.height * 100;
        return `<div class="g-tcell occupied" style="left:${left.toFixed(3)}%;top:${top.toFixed(3)}%;width:${w.toFixed(3)}%;height:${h.toFixed(3)}%">${unitInnerHTML(entry.unit, entry.teammate)}</div>`;
      }).join('');
      const imgStyle = `width:${(terrain.bundle.image.w / view.width * 100).toFixed(3)}%;height:${(terrain.bundle.image.h / view.height * 100).toFixed(3)}%;left:${(-view.left / view.width * 100).toFixed(3)}%;top:${(-view.top / view.height * 100).toFixed(3)}%`;
      return `<div class="g-board-frame${isFullBoss ? ' is-full' : ''}"><div class="g-tboard" style="aspect-ratio:${aspect.toFixed(4)}">` +
        `<img class="terrain-img" src="${terrain.url}" alt="" style="${imgStyle}">` +
        buildRouteSVG(plan) +
        `<div class="g-cells-layer">${cellsHtml}</div>` +
        sideTags +
        `</div></div>`;
    }

    const cols = isFullBoss ? 17 : 9;
    const maxCol = isFullBoss ? 18 : 10;
    const gridW = 488, gap = 2.5;
    const cellSize = (gridW - (cols - 1) * gap) / cols;
    const gridH = cellSize * 5 + 4 * gap;
    const plan = showRoutes && routeData
      ? window.Routes?.compute(routeData, st, null, null, { full: isFullBoss, activeSeat: st.mySeat, grid: { width: gridW, height: gridH, gap } })
      : null;
    const cells = [];
    for (let x = 6; x >= 2; x--) {
      for (let y = 2; y <= maxCol; y++) {
        let cls = 'g-gcell';
        if (x === 6) cls += ' wall';
        else if (x === 2 && (y === 2 || (isFullBoss && y === 18))) cls += ' gate-blue';
        else if ((x === 2 || x === 5) && y === 10) cls += ' gate-red';
        else if (x <= 5 && ((y >= 3 && y <= 9) || (isFullBoss && y >= 11 && y <= 17))) cls += ' deploy';
        const entry = display.units.get(`${x},${y}`);
        if (entry) cls += ' occupied';
        cells.push(`<div class="${cls}">${entry ? unitInnerHTML(entry.unit, entry.teammate) : ''}</div>`);
      }
    }
    return `<div class="g-board-frame is-grid${isFullBoss ? ' is-full' : ''}"><div class="g-gboard" style="grid-template-columns:repeat(${cols},1fr)">${cells.join('')}${buildRouteSVG(plan)}${sideTags}</div></div>`;
  }

  // ==================== 多局同流派最终层数汇总与折线 ====================
  function collectMultiMatchPoints(review, draft, extraData) {
    const proof = draft.proof || {};
    const filterMode = proof.chartFilter || 'bond';
    const dataSource = proof.chartDataSource || 'auto';
    const hiddenSet = new Set(Array.isArray(proof.hiddenMatchIds) ? proof.hiddenMatchIds : []);

    const primaryBond = (review.bondSeries || []).find((b) => b.isFaction) || review.bondSeries?.[0] || null;
    const primaryBondId = primaryBond?.id || extraData?.historyStats?.primaryBondId || '';
    const primaryBondName = primaryBond?.name || extraData?.historyStats?.primaryBondName || '';
    const stratBand = review.strategy?.band || review.strategy?.name || '';
    const stratSkill = review.strategy?.name || '';

    const skList = extraData?.sklandStatus?.cached?.recent || [];
    const localList = extraData?.historyStats?.allMatches || extraData?.historyStats?.recent || [];
    const useSkland = dataSource === 'skland' || (dataSource === 'auto' && skList.length > 0);

    const rawRows = [];
    if (useSkland && skList.length) {
      for (const r of skList) {
        const matchBond = primaryBondId
          ? (r.bonds || []).find((b) => b.id === primaryBondId || (primaryBondName && b.name === primaryBondName))
          : null;
        const topB = (r.bonds || []).find((b) => b.layer != null) || null;
        const layer = filterMode === 'bond' && matchBond?.layer != null
          ? matchBond.layer
          : (matchBond?.layer ?? r.topBondLayer ?? topB?.layer ?? 0);
        const bondName = filterMode === 'bond' && matchBond ? matchBond.name : (r.topBondName || topB?.name || '');
        const matchStrat = Boolean(
          (stratBand && (r.strategyName || '').includes(stratBand)) ||
          (stratSkill && (r.strategyName || '').includes(stratSkill)),
        );
        rawRows.push({
          id: `sk:${r.id || r.ts}`,
          ts: r.ts || 0,
          label: (r.date || '').slice(5, 10) || '近期',
          fullDate: r.date || '',
          strategy: r.strategyName || '',
          bondName,
          layer: Number(layer) || 0,
          win: Boolean(r.success),
          passRound: r.passRound || 0,
          matchesBond: Boolean(matchBond),
          matchesStrategy: matchStrat,
          source: '森空岛',
        });
      }
    } else {
      for (const r of localList) {
        const matchBond = primaryBondId
          ? (r.bondDetails || []).find((b) => b.id === primaryBondId || (primaryBondName && b.name === primaryBondName))
          : null;
        const layer = filterMode === 'bond' && matchBond?.stack != null
          ? matchBond.stack
          : (matchBond?.stack ?? r.topStack ?? 0);
        const bondName = filterMode === 'bond' && matchBond ? matchBond.name : (r.topBondName || '');
        rawRows.push({
          id: `loc:${r.name}`,
          ts: r.ts || 0,
          label: (r.date || '').slice(5, 10) || r.name.slice(5, 10),
          fullDate: r.date || r.name,
          strategy: r.strategy || '',
          bondName,
          layer: Number(layer) || 0,
          win: Boolean(r.cleared),
          passRound: r.maxRound || 0,
          matchesBond: Boolean(matchBond || r.sameBuild),
          matchesStrategy: Boolean(stratBand && (r.strategy || '').includes(stratBand)),
          source: '本地',
        });
      }
    }

    const filtered = rawRows
      .filter((r) => r.layer > 0)
      .filter((r) => {
        if (filterMode === 'bond') return r.matchesBond;
        if (filterMode === 'strategy') return r.matchesStrategy;
        if (filterMode === 'wins') return r.win;
        return true;
      })
      .sort((a, b) => a.ts - b.ts);

    const visible = filtered.filter((r) => !hiddenSet.has(r.id)).slice(-10);
    return {
      sourceLabel: useSkland && skList.length ? '森空岛官方战绩' : '本地实录',
      primaryBondName,
      stratBand,
      filterMode,
      allCandidates: filtered.slice(-16),
      points: visible,
    };
  }

  function renderMultiMatchStackSVG(dataset, theme) {
    const pts = dataset.points || [];
    if (!pts.length) return '';
    const uid = ++svgCounter;
    const W = 492, H = 196, padL = 36, padR = 24, padT = 20, padB = 26;
    const plotW = W - padL - padR, plotH = H - padT - padB;
    const vals = pts.map((p) => p.layer);
    const rawMax = Math.max(...vals, 50);
    const step = rawMax >= 400 ? 100 : rawMax >= 150 ? 50 : 25;
    const maxY = Math.ceil((rawMax * 1.14) / step) * step;
    const avg = Math.round(vals.reduce((a, b) => a + b, 0) / vals.length);
    const peak = Math.max(...vals);

    const xOf = (i) => padL + (pts.length === 1 ? plotW / 2 : (i / (pts.length - 1)) * plotW);
    const yOf = (v) => padT + plotH - (Math.max(0, v) / maxY) * plotH;

    const gradId = `mgrad-${uid}`;
    const parts = [
      `<defs><linearGradient id="${gradId}" x1="0" y1="0" x2="0" y2="1">` +
        `<stop offset="0%" stop-color="${theme.hex}" stop-opacity=".24"/>` +
        `<stop offset="100%" stop-color="${theme.hex}" stop-opacity=".0"/>` +
      `</linearGradient></defs>`,
    ];

    for (const v of [0, Math.round(maxY / 2), maxY]) {
      const y = yOf(v);
      parts.push(`<line x1="${padL}" y1="${y.toFixed(1)}" x2="${W - padR}" y2="${y.toFixed(1)}" stroke="rgba(255,255,255,.07)" stroke-dasharray="${v === 0 ? '' : '3 3'}"/>`);
      parts.push(`<text x="${padL - 7}" y="${(y + 3.5).toFixed(1)}" text-anchor="end" font-size="9.5" fill="#647284">${v}</text>`);
    }

    if (pts.length >= 2) {
      const ay = yOf(avg);
      parts.push(`<line x1="${padL}" y1="${ay.toFixed(1)}" x2="${W - padR}" y2="${ay.toFixed(1)}" stroke="rgba(${theme.rgb},.42)" stroke-dasharray="4 3" stroke-width="1"/>`);
      parts.push(`<text x="${W - padR}" y="${(ay + 12.5).toFixed(1)}" text-anchor="end" font-size="9.5" font-weight="700" fill="${theme.hex}" opacity=".88">均 ${avg}层</text>`);
    }

    const coords = pts.map((p, i) => [xOf(i), yOf(p.layer), p]);
    if (coords.length >= 2) {
      const area = `M${coords[0][0].toFixed(1)},${(padT + plotH).toFixed(1)} ` +
        coords.map(([x, y]) => `L${x.toFixed(1)},${y.toFixed(1)}`).join(' ') +
        ` L${coords[coords.length - 1][0].toFixed(1)},${(padT + plotH).toFixed(1)} Z`;
      parts.push(`<path d="${area}" fill="url(#${gradId})"/>`);
      parts.push(`<polyline points="${coords.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(' ')}" fill="none" stroke="${theme.hex}" stroke-width="2.4" stroke-linejoin="round" stroke-linecap="round"/>`);
    } else {
      const [x, y] = coords[0];
      parts.push(`<rect x="${(x - 20).toFixed(1)}" y="${y.toFixed(1)}" width="40" height="${(padT + plotH - y).toFixed(1)}" fill="url(#${gradId})" stroke="${theme.hex}" stroke-width="1.6"/>`);
    }

    for (const [x, y, p] of coords) {
      const isPeak = p.layer === peak;
      if (isPeak) parts.push(`<circle cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="8" fill="rgba(${theme.rgb},.20)"/>`);
      parts.push(`<circle cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="${isPeak ? 4.4 : 3.2}" fill="${p.win ? theme.hex : '#070b0f'}" stroke="${theme.hex}" stroke-width="1.9"/>`);
      parts.push(`<text x="${x.toFixed(1)}" y="${(y - 9).toFixed(1)}" text-anchor="middle" font-size="${isPeak ? 11.5 : 10}" font-weight="${isPeak ? 900 : 700}" fill="${isPeak ? theme.hex : '#e6edf5'}">${p.layer}</text>`);
      parts.push(`<text x="${x.toFixed(1)}" y="${H - 9}" text-anchor="middle" font-size="9.5" fill="#9aa7b8">${esc(p.label)}</text>`);
    }

    return `<svg viewBox="0 0 ${W} ${H}">${parts.join('')}</svg>`;
  }

  /** 冷峻单主题色调 4 座位伤害占比条 */
  function renderDamageChartHTML(damageRound, mySeat, theme) {
    if (!damageRound || typeof window.damageBars !== 'function') return '';
    const th = theme || FACTION_THEMES.default;
    const model = window.damageBars(damageRound);
    const isUnattr = (seg) => seg.kind === 'unattributed' || seg.name === '无来源干员';

    const MY_STOPS = [
      { bg: `rgba(${th.rgb}, 1)`,   ink: '#070b0f' },
      { bg: `rgba(${th.rgb}, .72)`, ink: '#070b0f' },
      { bg: `rgba(${th.rgb}, .44)`, ink: '#f8fafc' },
      { bg: '#94a3b8',              ink: '#070b0f' },
      { bg: '#64748b',              ink: '#f8fafc' },
      { bg: '#475569',              ink: '#e2e8f0' },
    ];
    const MATE_STOPS = [
      { bg: '#64748b', ink: '#f8fafc' },
      { bg: '#4f6076', ink: '#e2e8f0' },
      { bg: '#3e4e63', ink: '#cbd5e1' },
      { bg: '#334155', ink: '#cbd5e1' },
      { bg: '#283445', ink: '#94a3b8' },
    ];

    const myColorOf = new Map();
    const legend = [];
    let hasUnattributed = false;
    let hasOther = false;

    const mine = model.players.find((p) => p.seat === mySeat);
    if (mine) {
      for (const seg of mine.segments) {
        if (seg.kind === 'other') { hasOther = true; continue; }
        if (isUnattr(seg)) { hasUnattributed = true; continue; }
        if (!myColorOf.has(seg.name)) {
          const st = MY_STOPS[Math.min(myColorOf.size, MY_STOPS.length - 1)];
          myColorOf.set(seg.name, st);
          if (legend.length < 5) legend.push({ name: seg.name, color: st.bg });
        }
      }
    }

    const activePlayers = model.players.filter((p) => p.total != null);
    const displayPlayers = activePlayers.length ? activePlayers : model.players;
    const rows = displayPlayers.map((p) => {
      const pct = p.total == null ? 0 : Math.max(p.total > 0 ? 3 : 0, (p.total / model.maximum) * 100);
      const isMe = p.seat === mySeat;
      let mateIdx = 0;
      const segs = p.segments.map((seg) => {
        const w = p.total > 0 ? (seg.value / p.total) * 100 : 0;
        let bg = '#334155', ink = '#cbd5e1';
        if (seg.kind === 'other') { hasOther = true; bg = '#2d3748'; ink = '#cbd5e1'; }
        else if (isUnattr(seg)) { hasUnattributed = true; bg = '#475569'; ink = '#e2e8f0'; }
        else if (isMe) { const st = myColorOf.get(seg.name) || MY_STOPS.at(-1); bg = st.bg; ink = st.ink; }
        else { const st = MATE_STOPS[mateIdx++ % MATE_STOPS.length]; bg = st.bg; ink = st.ink; }
        const text = w >= 22 ? esc(seg.name) : '';
        return `<div class="k-dmg-seg" style="width:${w.toFixed(2)}%;background:${bg};color:${ink}">${text}</div>`;
      }).join('');
      const prefix = (p.source === 'ranking' || p.source === 'milestone') ? '≥ ' : '';
      return `<div class="k-dmg-row">` +
        `<div class="k-dmg-head"><span class="k-dmg-seat${isMe ? ' me' : ''}">${p.seat}P${isMe ? ' · 我方' : ''}</span>` +
        `<span class="k-dmg-val${isMe ? ' me' : ''}">${prefix}${fmtDmg(p.total)}</span></div>` +
        `<div class="k-dmg-track"><div class="k-dmg-bar" style="width:${pct.toFixed(2)}%">${segs}</div></div>` +
        `</div>`;
    }).join('');

    const tail = [
      ...(hasUnattributed ? ['<span><i style="background:#475569"></i>无来源</span>'] : []),
      ...(hasOther ? ['<span><i style="background:#2d3748"></i>队友/其他</span>'] : ['<span><i style="background:#64748b"></i>队友输出</span>']),
    ];
    const legHtml = (legend.length || tail.length)
      ? `<div class="k-dmg-legend">${legend.map((l) => `<span><i style="background:${l.color}"></i>${esc(l.name)}</span>`).join('')}${tail.join('')}</div>`
      : '';
    return `<div class="k-dmg-block">${rows}${legHtml}</div>`;
  }

  function renderShotHTML(media, visual, _badgeText, variant = 'round') {
    const crop = visual?.crop === 'full' ? 'crop-full' : 'crop-battle';
    const cls = `k-shot-frame ${crop} v-${variant}`;
    if (media?.url) {
      return `<div class="${cls}"><img src="${media.url}" alt=""></div>`;
    }
    const msg = media?.loading ? '正在抽取实机画面…' : '实机画面准备中…';
    return `<div class="${cls} is-empty"><span>${msg}</span></div>`;
  }

  function formatTraitHTML(raw) {
    let s = esc(String(raw || '').replace(/\n+/g, ' '));
    s = s.replace(/&lt;([^&]{1,18})&gt;/g, '<span class="t-trig">&lt;$1&gt;</span>');
    s = s.replace(/([+-]?\d+(?:\.\d+)?%?)/g, '<span class="t-num">$1</span>');
    return s;
  }

  function resolveOpGroups(draft) {
    if (Array.isArray(draft?.opGroups) && draft.opGroups.length > 0) {
      return draft.opGroups.map((g, i) => ({
        id: String(g?.id || `grp-${i + 1}`),
        title: typeof g?.title === 'string' ? g.title : '',
        mode: g?.mode === 'cluster' ? 'cluster' : 'individual',
      }));
    }
    return [
      { id: 'grp-1', title: resolveHeading(draft, 'operatorsCarry', HEADING_DEFAULTS.operatorsCarry), mode: 'individual' },
      { id: 'grp-2', title: resolveHeading(draft, 'operatorsSupport', HEADING_DEFAULTS.operatorsSupport), mode: 'cluster' },
    ];
  }

  function resolveAllOperators(review, draft) {
    const groups = resolveOpGroups(draft);
    const groupIds = new Set(groups.map((g) => g.id));
    const firstGrp = groups[0]?.id || 'grp-1';
    const secondGrp = groups[1]?.id || firstGrp;
    const opsMap = draft?.operators || {};
    const seen = new Set();
    const out = [];

    const decorate = (baseOp, idx, isExtra = false) => {
      const cfg = opsMap[baseOp.name] || {};
      const defaultGrp = CARRY_ROLES.has(cfg.role || baseOp.suggestedRole) ? firstGrp : secondGrp;
      const groupId = cfg.groupId && groupIds.has(cfg.groupId) ? cfg.groupId : defaultGrp;
      const equips = Array.isArray(cfg.equips)
        ? cfg.equips.filter(Boolean)
        : (baseOp.equips || []).filter(Boolean);
      const elite = typeof cfg.elite === 'boolean' ? cfg.elite : Boolean(baseOp.elite);
      const order = typeof cfg.order === 'number' && Number.isFinite(cfg.order) ? cfg.order : idx;
      return {
        ...baseOp,
        elite,
        equips,
        groupId,
        order,
        isExtra,
      };
    };

    (review?.operators || []).forEach((op, idx) => {
      seen.add(op.name);
      out.push(decorate(op, idx, false));
    });

    const catByName = new Map((review?.operatorCatalog || []).map((o) => [o.name, o]));
    if (!catByName.size) {
      for (const cov of (review?.covenantCatalog || [])) {
        for (const m of (cov.members || [])) {
          if (!catByName.has(m.name)) catByName.set(m.name, { name: m.name, av: m.av, tier: m.tier, bonds: [cov.id], traitNormal: '', traitElite: '' });
        }
      }
    }

    const extraNames = Array.isArray(draft?.extraOperators) ? draft.extraOperators : [];
    extraNames.forEach((nm, eIdx) => {
      if (!nm || seen.has(nm)) return;
      seen.add(nm);
      const cat = catByName.get(nm);
      out.push(decorate({
        name: nm,
        av: cat?.av || '',
        tier: cat?.tier || 0,
        elite: true,
        isDiy: false,
        equips: [],
        firstRound: 0,
        inFinalBoard: false,
        bossDamage: 0,
        suggestedRole: (cat?.tier || 0) >= 5 ? '高费主力' : '成型组件',
        bonds: cat?.bonds || [],
        traitNormal: cat?.traitNormal || '',
        traitElite: cat?.traitElite || '',
      }, 1000 + eIdx, true));
    });

    return out;
  }

  function resolveCheckedOperators(review, draft) {
    return resolveAllOperators(review, draft)
      .filter((op) => Boolean(draft?.operators?.[op.name]?.checked))
      .sort((a, b) => a.order - b.order);
  }

  // ==================== P1 冷峻阵营图腾光环 + 巨字海报 + 高清发光盟约章 + 精锐主力横阵 ====================
  function coverSlideHTML(review, draft, terrainMap, routeData, mediaCache, theme) {
    const m = review.meta;
    const checkedOps = resolveCheckedOperators(review, draft).slice(0, 6);
    const activeBonds = [
      ...review.finalBonds.filter((b) => b.active && b.stack).sort((a, b) => (b.stackCount ?? 0) - (a.stackCount ?? 0)),
      ...review.finalBonds.filter((b) => b.active && !b.stack && b.id !== 'emptyShip' && b.id !== 'soloShip').sort((a, b) => b.tier - a.tier),
    ].slice(0, 4);

    const mainBondId = review.bondSeries?.[0]?.id
      || activeBonds[0]?.id
      || review.finalBonds.find((b) => b.active)?.id
      || '';

    const cVis = draft.coverVisual || { mode: 'board', crop: 'battle' };
    const useShot = cVis.mode === 'video' || cVis.mode === 'image';
    const media = mediaCache?.get('cover');

    let bgHtml = '';
    if (useShot && media?.url) {
      const cls = cVis.crop === 'full' ? 'cover-full' : 'cover-top-battle';
      bgHtml = `<img class="${cls}" src="${media.url}" alt="">`;
    } else if (!useShot) {
      bgHtml = `<div class="k-cover-board">${renderBoardHTML(review.finalState, terrainMap, routeData, { fullBoss: false, showRoutes: false })}</div>`;
    }

    const rawTitle = (draft.title || '').trim() || `${m.modeName} | **流派攻略**`;
    const parts = rawTitle.split(/\s*\|\s*|\r?\n/).map((s) => s.trim()).filter(Boolean);
    const sizeClsOf = (plain) => (plain.length > 11 ? ' is-long' : plain.length > 8 ? ' is-mid' : '');
    let headlinesHtml = '';
    if (parts.length >= 2) {
      const topLine = parts[0].replace(/\*\*/g, '');
      const mainRaw = parts.slice(1).join(' ');
      const plainMain = mainRaw.replace(/\*\*/g, '');
      const strippedBold = mainRaw.replace(/\*\*[^*]+\*\*/g, '').trim();
      const hasPartialHighlight = mainRaw.includes('**') && strippedBold.length > 0;
      headlinesHtml =
        `<div class="e-cov-t1">${esc(topLine)}</div>` +
        (hasPartialHighlight
          ? `<h1 class="e-cov-t2 is-white${sizeClsOf(plainMain)}">${richTextHTML(mainRaw)}</h1>`
          : `<h1 class="e-cov-t2${sizeClsOf(plainMain)}">${esc(plainMain)}</h1>`);
    } else {
      const plain = rawTitle.replace(/\*\*/g, '');
      headlinesHtml =
        `<h1 class="e-cov-t2 is-white${sizeClsOf(plain)}">${richTextHTML(rawTitle)}</h1>`;
    }

    const emblemHaloHtml = mainBondId
      ? `<div class="e-cov-emblem-halo"><span class="e-cov-emblem-ico" style="--emblem:url('${bondUrl(mainBondId)}')"></span></div>`
      : '';

    const focusMode = draft.coverFocus || 'orbs'; // 'orbs' | 'strip' | 'none'
    let centerFocusHtml = '';
    if (focusMode === 'strip') {
      const stripMedia = (cVis.mode === 'video' && media?.url)
        ? media
        : (mediaCache?.get('proof0')?.url ? mediaCache.get('proof0') : (mediaCache?.get('boss')?.url ? mediaCache.get('boss') : null));
      if (stripMedia?.url) {
        centerFocusHtml = `<div class="e-cov-strip-wrap"><div class="k-bond-strip-crop"><img class="crop-bond-strip" src="${stripMedia.url}" alt=""></div></div>`;
      }
    } else if (focusMode !== 'none' && activeBonds.length) {
      centerFocusHtml = `<div class="e-cov-orbs">${activeBonds.map((b, idx) => {
        const val = b.stack && b.stackCount != null ? String(b.stackCount) : roman(b.tier);
        return `<div class="e-cov-orb-it${idx === 0 ? ' is-main' : ''}">` +
          `<span class="e-orb"><i class="k-bond-ico" style="--icon:url('${bondUrl(b.id)}')"></i></span>` +
          `<div class="e-cov-orb-txt"><span class="e-cov-orb-nm">${esc(b.name)}</span><span class="e-cov-orb-val">${esc(val)}</span></div>` +
        `</div>`;
      }).join('')}</div>`;
    }

    const dividerHtml = centerFocusHtml && checkedOps.length ? `<div class="e-cov-divider"></div>` : '';

    return `<article class="g-card card-cover" style="${themeStyle(theme)}">` +
      `<div class="e-cov-stage">` +
        `<div class="e-cov-bg">${bgHtml}</div>` +
        `<div class="e-cov-scrim"></div>` +
        emblemHaloHtml +
        `<div class="e-cov-headlines">` +
          headlinesHtml +
          (draft.subtitle.trim() ? `<p class="e-cov-sub">${richTextHTML(draft.subtitle.trim())}</p>` : '') +
        `</div>` +
      `</div>` +
      `<div class="e-cov-lower">` +
        centerFocusHtml +
        dividerHtml +
        (checkedOps.length
          ? `<div class="e-cov-ops">${checkedOps.map((op) => `<div class="e-cov-op">${opSquareHTML(op, op.equips.length > 0)}<span>${esc(op.name)}</span></div>`).join('')}</div>`
          : '') +
      `</div>` +
      `</article>`;
  }

  // ==================== P2 战绩与多局叠层（无角标、无副说小字、无页脚） ====================
  function proofSlideHTML(review, draft, mediaCache, extraData, theme) {
    const proof = draft.proof || {};
    const shots = (proof.shots || []).filter((s) => s.enabled).slice(0, 3);
    const hasManyStrips = shots.length >= 2;

    const validStripHtmls = shots.map((s) => {
      const m = mediaCache?.get(s.id);
      if (!m?.url) return '';
      const cropCls = s.crop === 'full' ? 'crop-full' : 'crop-bond-strip';
      return `<div class="k-bond-strip-crop"><img class="${cropCls}" src="${m.url}" alt=""></div>`;
    }).filter(Boolean);

    const stripsHtml = validStripHtmls.length
      ? `<div>${h1HTML(draft, 'proofStrips')}` +
        `<div class="k-strips-stack">${validStripHtmls.join('')}</div></div>`
      : '';

    const recMode = proof.recordSource || 'image';
    const pastedRec = mediaCache?.get('proofRecordImg');
    const skCached = extraData?.sklandStatus?.cached || null;
    const hist = extraData?.historyStats || null;

    let recSectionHtml = '';
    if (recMode === 'image' && pastedRec?.url) {
      recSectionHtml = `<div>${h1HTML(draft, 'proofRecord', HEADING_DEFAULTS.proofRecordImg)}` +
        `<div class="e-rec-img${hasManyStrips ? ' compact' : ''}"><img src="${pastedRec.url}" alt=""></div></div>`;
    } else {
      const preferSk = recMode === 'skland' || (recMode === 'image' && skCached?.recent?.length);
      if (preferSk && skCached?.recent?.length) {
        const rows = skCached.recent.slice(0, hasManyStrips ? 5 : 6);
        recSectionHtml = `<div>${h1HTML(draft, 'proofRecord', HEADING_DEFAULTS.proofRecord)}` +
          `<div class="e-rec-lines">${rows.map((r) =>
            `<div class="e-rec-line">` +
              `<span class="dt">${esc((r.date || '').slice(5, 16))}</span>` +
              `<span class="st">${esc(r.strategyName || '—')}</span>` +
              `<span class="bd">${esc(r.bonds.slice(0, 3).map((b) => b.name).join(' / '))}</span>` +
              `<span class="ly">${r.topBondLayer != null ? `${r.topBondLayer}层` : '—'}</span>` +
              `<span class="rs${r.success ? '' : ' loss'}">${r.success ? `R${r.passRound || 15}通` : `R${r.passRound}止`}</span>` +
            `</div>`,
          ).join('')}</div></div>`;
      } else if (hist?.recent?.length) {
        const rows = hist.recent.slice(0, hasManyStrips ? 5 : 6);
        recSectionHtml = `<div>${h1HTML(draft, 'proofRecord', HEADING_DEFAULTS.proofRecord)}` +
          `<div class="e-rec-lines">${rows.map((r) =>
            `<div class="e-rec-line">` +
              `<span class="dt">${esc((r.date || '').slice(5, 16) || r.name.slice(5, 10))}</span>` +
              `<span class="st">${esc(r.strategy || '—')}</span>` +
              `<span class="bd">${esc(r.bondAbbr || r.bonds.slice(0, 3).join('/'))}</span>` +
              `<span class="ly">${r.topStack > 0 ? `${r.topStack}层` : '—'}</span>` +
              `<span class="rs${r.cleared ? '' : ' loss'}">${r.cleared ? `R${r.secretFailed ? Math.max(1, r.maxRound - 1) : r.maxRound}通` : `R${r.maxRound}止`}</span>` +
            `</div>`,
          ).join('')}</div></div>`;
      }
    }

    const curveMode = proof.curveSource || 'chart';
    let curveHtml = '';
    if (curveMode === 'image') {
      const cImg = mediaCache?.get('proofCurveImg');
      if (cImg?.url) {
        curveHtml = `<div>${h1HTML(draft, 'proofChart', HEADING_DEFAULTS.proofChartImg)}` +
          `<div class="e-rec-img"><img src="${cImg.url}" alt=""></div></div>`;
      }
    } else {
      const ds = collectMultiMatchPoints(review, draft, extraData);
      const svg = renderMultiMatchStackSVG(ds, theme);
      if (svg) {
        curveHtml = `<div style="display:flex;flex-direction:column;flex:1;min-height:0">${h1HTML(draft, 'proofChart', HEADING_DEFAULTS.proofChart)}` +
          `<div class="k-multi-chart">${svg}</div></div>`;
      }
    }

    const noteHtml = (proof.note || '').trim()
      ? `<div class="e-prose">${richTextHTML(proof.note.trim())}</div>` : '';

    return `<article class="g-card card-proof" style="${themeStyle(theme)}">` +
      stripsHtml +
      recSectionHtml +
      curveHtml +
      noteHtml +
      `</article>`;
  }

  function estimateLines(text, charsPerLine = 37) {
    const s = String(text || '').trim();
    if (!s) return 0;
    return s.split(/\r?\n/).reduce((sum, line) => sum + Math.max(1, Math.ceil(line.length / charsPerLine)), 0);
  }

  // ==================== P3 总体思路 & 升本阵容演进 ====================
  function buildStrategyTopHTML(review, draft) {
    const strat = review.strategy;
    if (strat) {
      return `<div class="e-strat-block">` +
        h1HTML(draft, 'strategyMain', HEADING_DEFAULTS.strategyMain) +
        `<div class="e-strat-head"><span class="e-strat-band">${esc(strat.band || strat.name)}</span>${strat.band && strat.name ? `<span class="e-strat-skill">${esc(strat.name)}</span>` : ''}</div>` +
        (draft.showOfficialStrategyDesc !== false && strat.desc ? `<div class="e-strat-desc">${esc(strat.desc)}</div>` : '') +
        (draft.strategyNote?.trim() ? `<div class="e-prose" style="margin-top:4px">${richTextHTML(draft.strategyNote.trim())}</div>` : '') +
      `</div>`;
    }
    if (draft.strategyNote?.trim()) {
      return `<div class="e-strat-block">${h1HTML(draft, 'strategyMain', '总体思路')}<div class="e-prose">${richTextHTML(draft.strategyNote.trim())}</div></div>`;
    }
    return '';
  }

  function buildUpgradeTimelineHTML(review, draft, dense = false) {
    const steps = (draft.upgradeSteps || []).slice(0, 6);
    if (!steps.length) return '';
    return `<div style="display:flex;flex-direction:column;flex:1;min-height:0">` +
      h1HTML(draft, 'upgradeTimeline', HEADING_DEFAULTS.upgradeTimeline) +
      `<div class="e-timeline${dense ? ' dense' : ''}">${steps.map((st) => {
        const rd = review.rounds.find((r) => r.round === Number(st.round));
        const revStep = (review.upgradeSteps || []).find((u) => u.round === Number(st.round));
        const boardOps = rd
          ? (rd.preBattleState.board || [])
              .slice()
              .sort((a, b) => (b.lv || 0) - (a.lv || 0) || Number(Boolean(b.star)) - Number(Boolean(a.star)))
              .map((u) => ({ name: u.n, av: u.av || '', tier: u.lv || 0, elite: Boolean(u.star), equips: (u.eqn || []).filter((e) => e && !e.startsWith('#')) }))
          : (revStep?.board || []);
        const shownOps = boardOps.slice(0, 10);
        const activeBonds = rd
          ? (rd.summary.peakBonds?.length ? rd.summary.peakBonds : rd.summary.activeBonds || []).slice(0, 5)
          : (revStep?.bonds || []).slice(0, 5);
        return `<div class="e-tl-row">` +
          `<div class="e-tl-left">` +
            `<span class="e-tl-rd">R${esc(st.round)}</span>` +
            `<span class="e-tl-term">升${esc(st.term)}本</span>` +
          `</div>` +
          `<div class="e-tl-main">` +
            `<div class="e-tl-ops${shownOps.length >= 9 ? ' ops-many' : ''}">${shownOps.map((op) => opSquareHTML(op, true)).join('')}</div>` +
            `<div class="e-tl-bonds">` +
              activeBonds.map((b) =>
                `<span class="e-bond-inline"><i class="k-bond-ico" style="--icon:url('${bondUrl(b.id)}')"></i>${esc(b.name)}${b.stackCount != null ? ` <b>${b.stackCount}</b>` : ` ${roman(b.tier)}`}</span>`,
              ).join('') +
              (st.note?.trim() ? `<span class="e-tl-note">${richTextHTML(st.note.trim())}</span>` : '') +
            `</div>` +
          `</div>` +
        `</div>`;
      }).join('')}</div>` +
    `</div>`;
  }

  function strategySlideHTML(review, draft, theme, dense = false) {
    const stratHtml = buildStrategyTopHTML(review, draft);
    const tlHtml = buildUpgradeTimelineHTML(review, draft, dense);
    return `<article class="g-card card-strategy" style="${themeStyle(theme)}">` +
      stratHtml +
      (stratHtml && tlHtml ? `<div class="e-rule"></div>` : '') +
      tlHtml +
      `</article>`;
  }

  function strategyOnlySlideHTML(review, draft, theme) {
    return `<article class="g-card card-strategy" style="${themeStyle(theme)}">` +
      buildStrategyTopHTML(review, draft) +
      `</article>`;
  }

  function upgradeOnlySlideHTML(review, draft, theme) {
    const steps = (draft.upgradeSteps || []).slice(0, 6);
    return `<article class="g-card card-strategy" style="${themeStyle(theme)}">` +
      buildUpgradeTimelineHTML(review, draft, steps.length >= 6) +
      `</article>`;
  }

  // ==================== P4 & P5 核心干员 + 外援小盟约（自定义分组小标、装备自由调整、无上限多页自动拆分） ====================
  function resolveOperatorTrait(op, draft) {
    const showTraits = draft.showOfficialTraits !== false;
    const cfg = draft.operators?.[op.name] || {};
    const custom = (cfg.traitText || '').trim();
    if (custom) return { text: custom, isCustom: true };
    if (!showTraits) return { text: '', isCustom: false };
    const useElite = (cfg.traitMode || (op.elite ? 'elite' : 'normal')) === 'elite';
    return { text: (useElite ? (op.traitElite || op.traitNormal) : (op.traitNormal || op.traitElite)) || '', isCustom: false };
  }

  function paginateOperatorBlocks(review, draft) {
    const checkedOps = resolveCheckedOperators(review, draft);
    if (!checkedOps.length) return { pages: [], compactEstH: 0 };
    const groups = resolveOpGroups(draft);
    const byGrp = new Map(groups.map((g) => [g.id, []]));
    const fallbackId = groups[0]?.id || 'grp-1';
    for (const op of checkedOps) {
      const gid = byGrp.has(op.groupId) ? op.groupId : fallbackId;
      byGrp.get(gid).push(op);
    }

    const activeGroups = groups
      .map((grp) => ({ grp, ops: byGrp.get(grp.id) || [] }))
      .filter((x) => x.ops.length > 0);

    const estIndividualH = (op, compact = false) => {
      const cfg = draft.operators?.[op.name] || {};
      const tr = resolveOperatorTrait(op, draft);
      const note = (cfg.note || '').trim();
      const headH = (compact ? 20 : 24) + (op.equips.length >= 3 ? 18 : 0);
      const trLines = tr.text ? Math.min(3, estimateLines(tr.text, compact ? 31 : 28)) : 0;
      const noteLines = note ? estimateLines(note, compact ? 31 : 28) : 0;
      const lineH = compact ? 15.8 : 18.5;
      const bodyH = headH + (trLines + noteLines) * lineH;
      return Math.max(compact ? 48 : 60, bodyH + 6) + (compact ? 7 : 15);
    };

    const estClusterH = (opsChunk, hasTitle, compact = false) => {
      const lineH = compact ? 15.6 : 18.4;
      const leftH = opsChunk.reduce((sum, op) => {
        const cfg = draft.operators?.[op.name] || {};
        const note = (cfg.note || '').trim();
        const tr = resolveOperatorTrait(op, draft);
        const raw = `${op.name}：${op.equips.join(' ')} ${note || tr.text || '组件'}`;
        const lns = Math.min(3, Math.max(1, estimateLines(raw, compact ? 25 : 22)));
        return sum + lns * lineH + (compact ? 3 : 5.5);
      }, 0);
      const n = opsChunk.length;
      const rows = n <= 3 ? 1 : (n <= 6 ? 2 : Math.ceil(n / 4));
      const avSz = compact ? (n === 4 ? 40 : 38) : (n === 4 ? 48 : 45);
      const rightH = rows * avSz + Math.max(0, rows - 1) * 6;
      return (hasTitle ? (compact ? 20 : 25) : 0) + Math.max(leftH, rightH) + (compact ? 8 : 18);
    };

    // 先将每个分组拆成原子排块，保证单组人数过多也能跨页不断裂
    const blocks = [];
    for (const { grp, ops } of activeGroups) {
      const hasTitle = Boolean(grp.title.trim());
      if (grp.mode === 'cluster') {
        for (let i = 0; i < ops.length; i += 8) {
          const chunk = ops.slice(i, i + 8);
          blocks.push({
            grp,
            mode: 'cluster',
            showTitle: hasTitle,
            isCont: i > 0,
            ops: chunk,
            spaciousH: estClusterH(chunk, hasTitle, false),
            compactH: estClusterH(chunk, hasTitle, true),
          });
        }
      } else {
        blocks.push({
          grp,
          mode: 'individual-group',
          showTitle: hasTitle,
          ops,
        });
      }
    }

    const H1_SPACIOUS = resolveHeading(draft, 'operatorsMain', HEADING_DEFAULTS.operatorsMain) ? 34 : 0;
    const PAGE_BUDGET = 618;
    const pages = [];
    let curBlocks = [];
    let curH = H1_SPACIOUS;

    const flushPage = () => {
      if (curBlocks.length) {
        pages.push(curBlocks);
        curBlocks = [];
        curH = H1_SPACIOUS;
      }
    };

    for (const blk of blocks) {
      if (blk.mode === 'cluster') {
        if (curBlocks.length > 0 && curH + blk.spaciousH > PAGE_BUDGET) flushPage();
        const showTitleNow = blk.showTitle && (!blk.isCont || curBlocks.length === 0);
        curBlocks.push({ ...blk, showTitle: showTitleNow });
        curH += blk.spaciousH;
      } else {
        let idx = 0;
        while (idx < blk.ops.length) {
          const titleH = blk.showTitle ? 25 : 0;
          const firstOpH = estIndividualH(blk.ops[idx], false);
          if (curBlocks.length > 0 && curH + titleH + firstOpH > PAGE_BUDGET) flushPage();
          const subOps = [];
          curH += titleH;
          while (idx < blk.ops.length) {
            const h = estIndividualH(blk.ops[idx], false);
            if (subOps.length > 0 && curH + h > PAGE_BUDGET) break;
            subOps.push(blk.ops[idx]);
            curH += h;
            idx++;
          }
          curBlocks.push({
            grp: blk.grp,
            mode: 'individual',
            showTitle: blk.showTitle,
            ops: subOps,
            compactH: (blk.showTitle ? 20 : 0) + subOps.reduce((s, o) => s + estIndividualH(o, true), 0),
          });
          if (idx < blk.ops.length) flushPage();
        }
      }
    }
    flushPage();

    const compactEstH = (resolveHeading(draft, 'operatorsMain', HEADING_DEFAULTS.operatorsMain) ? 26 : 0)
      + (pages[0] || []).reduce((s, b) => s + (b.compactH || 0), 0);

    return { pages, compactEstH };
  }

  function renderOperatorBlocksHTML(blocks, draft) {
    if (!blocks?.length) return '';
    const groupsHtml = blocks.map((blk) => {
      const titleTxt = (blk.grp.title || '').trim();
      const h2 = blk.showTitle && titleTxt
        ? `<div class="e-h2"><span class="e-h2-t" data-grp-id="${esc(blk.grp.id)}">${richTextHTML(titleTxt)}</span></div>`
        : '';

      if (blk.mode === 'cluster') {
        const linesHtml = blk.ops.map((op) => {
          const cfg = draft.operators?.[op.name] || {};
          const note = (cfg.note || '').trim();
          const tr = resolveOperatorTrait(op, draft);
          const eqInline = op.equips.length
            ? `<span class="e-comp-eqs">${op.equips.map((eq) => `<span class="k-eq-inline"><img src="${equipUrl(eq)}" alt="" onerror="this.remove()">${esc(eq)}</span>`).join('')}</span>`
            : '';
          const body = note
            ? richTextHTML(note)
            : (tr.text ? (tr.isCustom ? richTextHTML(tr.text) : formatTraitHTML(tr.text)) : esc(op.equips.length ? '' : '凑盟约组件'));
          return `<div class="e-comp-line"><b>${esc(op.name)}${body || eqInline ? '：' : ''}</b>${eqInline}${body}</div>`;
        }).join('');
        const countAttr = Math.min(8, blk.ops.length);
        const avsHtml = blk.ops.map((op) => opSquareHTML(op, op.equips.length > 0)).join('');
        return `<div>${h2}<div class="e-comp-cluster"><div class="e-comp-lines">${linesHtml}</div><div class="e-comp-avs" data-count="${countAttr}">${avsHtml}</div></div></div>`;
      }

      const itemsHtml = blk.ops.map((op) => {
        const cfg = draft.operators?.[op.name] || {};
        const tr = resolveOperatorTrait(op, draft);
        const note = (cfg.note || '').trim();
        const eqHtml = op.equips.map((eq) =>
          `<span class="k-eq-inline"><img src="${equipUrl(eq)}" alt="" onerror="this.remove()">${esc(eq)}</span>`,
        ).join('');
        return `<div class="e-carry-item">` +
          `<div class="e-carry-body">` +
            `<div class="e-carry-head">` +
              `<span class="e-carry-name">${esc(op.name)}</span>` +
              eqHtml +
            `</div>` +
            (tr.text ? `<div class="e-carry-trait">${tr.isCustom ? richTextHTML(tr.text) : formatTraitHTML(tr.text)}</div>` : '') +
            (note ? `<div class="e-carry-note">${richTextHTML(note)}</div>` : '') +
          `</div>` +
          `<div class="e-carry-av">${opSquareHTML(op, op.equips.length > 0)}</div>` +
        `</div>`;
      }).join('');
      return `<div>${h2}<div class="e-carry-list">${itemsHtml}</div></div>`;
    }).join('');

    return `<div>${h1HTML(draft, 'operatorsMain', HEADING_DEFAULTS.operatorsMain)}<div class="e-op-groups">${groupsHtml}</div></div>`;
  }

  function formatBondDescLines(def) {
    const raw = String(def?.desc || '').trim();
    if (!raw) return [];
    const lines = raw.split(/\r?\n+/).map((s) => s.trim()).filter(Boolean);
    const tiers = Array.isArray(def?.tiers) ? def.tiers : [];
    return lines.map((ln, idx) => {
      if (idx === 0 && tiers.length >= 1 && !/^(?:在场|激活时|（)/.test(ln)) {
        const prefix = def.bench ? `${tiers[0]}名激活` : `在场${tiers[0]}名`;
        return { prefix, body: ln };
      }
      const m1 = /^(在场\d+名(?:不同)?(?:【[^】]+】|精锐状态的)干员)\s*(.+)$/.exec(ln);
      if (m1) return { prefix: m1[1], body: m1[2] };
      const m2 = /^((?:首次)?达到\d+层)\s*(.+)$/.exec(ln);
      if (m2) return { prefix: m2[1], body: m2[2] };
      return { prefix: '', body: ln };
    });
  }

  function formatBondDescHTML(def) {
    const parsed = formatBondDescLines(def);
    if (!parsed.length) return '';
    return parsed.map(({ prefix, body }) => {
      let s = esc(body);
      s = s.replace(/([+-]?\d+(?:\.\d+)?%?)/g, '<span class="t-num">$1</span>');
      const preHtml = prefix ? `<span class="t-trig">&lt;${esc(prefix)}&gt;</span> ` : '';
      return `<div>${preHtml}${s}</div>`;
    }).join('');
  }

  function paginateSubBondBlocks(review, draft) {
    const catalogById = new Map((review.covenantCatalog || []).map((c) => [c.id, c]));
    const picked = (draft.subBonds || []).filter((s) => s.enabled && catalogById.has(s.id));
    if (!picked.length) return { pages: [], compactEstH: 0, maxOpsInItem: 0 };
    const showDesc = draft.showBondDesc !== false;
    const subNoteTrim = (draft.subBondNote || '').trim();
    const noteSpaciousH = subNoteTrim ? estimateLines(subNoteTrim, 32) * 18.5 + 12 : 0;
    const noteCompactH = subNoteTrim ? estimateLines(subNoteTrim, 34) * 16 + 10 : 0;

    let maxOpsInItem = 0;
    const entries = picked.map((item) => {
      const def = catalogById.get(item.id);
      const selectedNames = Array.isArray(item.ops) ? item.ops : def.members.slice(0, 4).map((m) => m.name);
      if (selectedNames.length > maxOpsInItem) maxOpsInItem = selectedNames.length;
      const opsRowsSpacious = selectedNames.length ? Math.max(1, Math.ceil(selectedNames.length / 5)) : 0;
      const opsRowsCompact = selectedNames.length ? Math.max(1, Math.ceil(selectedNames.length / 5)) : 0;
      const itemNote = (item.note || '').trim();

      const descParsed = showDesc ? formatBondDescLines(def) : [];
      const descVisualLinesSpacious = descParsed.reduce((sum, x) => {
        const fullLen = (x.prefix ? x.prefix.length + 3 : 0) + x.body.length;
        return sum + Math.max(1, Math.ceil(fullLen / 31));
      }, 0);
      const descVisualLinesCompact = descParsed.reduce((sum, x) => {
        const fullLen = (x.prefix ? x.prefix.length + 3 : 0) + x.body.length;
        return sum + Math.max(1, Math.ceil(fullLen / 34));
      }, 0);
      const descSpaciousH = descParsed.length ? descVisualLinesSpacious * 18 + (descParsed.length - 1) * 3 : 0;
      const descCompactH = descParsed.length ? descVisualLinesCompact * 15.6 + (descParsed.length - 1) * 2.5 : 0;

      const itemNoteSpaciousH = itemNote ? estimateLines(itemNote, 30) * 18 : 0;
      const itemNoteCompactH = itemNote ? estimateLines(itemNote, 32) * 15.5 : 0;
      const spaciousH = Math.max(58, 23 + descSpaciousH + opsRowsSpacious * 35 + itemNoteSpaciousH) + 18;
      const compactH = Math.max(46, 20 + descCompactH + opsRowsCompact * 28 + itemNoteCompactH) + 7;
      return { item, def, selectedNames, spaciousH, compactH };
    });

    const H1_SPACIOUS = resolveHeading(draft, 'subBondsMain', HEADING_DEFAULTS.subBondsMain) ? 34 : 0;
    const PAGE_BUDGET = 618;
    const pages = [];
    let cur = [];
    let curH = H1_SPACIOUS;
    for (const ent of entries) {
      if (cur.length > 0 && curH + ent.spaciousH > PAGE_BUDGET) {
        pages.push({ entries: cur, withNote: false });
        cur = [];
        curH = H1_SPACIOUS;
      }
      cur.push(ent);
      curH += ent.spaciousH;
    }
    if (cur.length) {
      if (noteSpaciousH > 0 && cur.length > 1 && curH + noteSpaciousH > PAGE_BUDGET + 16) {
        const lastEnt = cur.pop();
        pages.push({ entries: cur, withNote: false });
        pages.push({ entries: [lastEnt], withNote: true });
      } else {
        pages.push({ entries: cur, withNote: true });
      }
    }

    const compactEstH = (resolveHeading(draft, 'subBondsMain', HEADING_DEFAULTS.subBondsMain) ? 26 : 0)
      + (pages[0]?.entries || []).reduce((s, e) => s + e.compactH, 0)
      + (pages.length === 1 ? noteCompactH : 0);

    return { pages, compactEstH, maxOpsInItem };
  }

  function renderSubBondPageSectionHTML(pageObj, review, draft, isSpacious = false) {
    if (!pageObj?.entries?.length) return '';
    const showDesc = draft.showBondDesc !== false;
    const catAvByName = new Map((review.operatorCatalog || []).map((o) => [o.name, o]));

    const itemsHtml = pageObj.entries.map(({ item, def, selectedNames }) => {
      const memberMap = new Map(def.members.map((m) => [m.name, m]));
      const opsHtml = selectedNames.map((nm) => {
        const m = memberMap.get(nm);
        const fallbackOp = review.operators.find((o) => o.name === nm) || catAvByName.get(nm);
        const av = m?.av || fallbackOp?.av || '';
        const tier = m?.tier || fallbackOp?.tier || 0;
        const played = Boolean(m?.played || m?.inFinal);
        return `<span class="e-sub-op${played ? ' played' : ''}">${opSquareHTML({ name: nm, av, tier, elite: false })}${esc(nm)}</span>`;
      }).join('');
      const note = (item.note || '').trim();
      const descHtml = showDesc ? formatBondDescHTML(def) : '';
      return `<div class="e-sub-item">` +
        `<div class="e-sub-left">` +
          `<div class="e-sub-head"><span class="e-sub-name">${esc(def.name)}</span></div>` +
          (descHtml ? `<div class="e-sub-desc">${descHtml}</div>` : '') +
          (opsHtml ? `<div class="e-sub-ops">${opsHtml}</div>` : '') +
          (note ? `<div class="e-carry-note">${richTextHTML(note)}</div>` : '') +
        `</div>` +
        `<div class="e-sub-orb-col">` +
          `<span class="e-orb${isSpacious ? ' lg' : ''}"><i class="k-bond-ico" style="--icon:url('${bondUrl(def.id)}')"></i></span>` +
        `</div>` +
      `</div>`;
    }).join('');

    const subNote = pageObj.withNote && (draft.subBondNote || '').trim()
      ? `<div class="e-prose" style="margin-top:8px">${richTextHTML(draft.subBondNote.trim())}</div>` : '';

    return `<div style="${isSpacious ? 'display:flex;flex-direction:column;flex:1;min-height:0' : ''}">` +
      h1HTML(draft, 'subBondsMain', HEADING_DEFAULTS.subBondsMain) +
      `<div class="e-sub-list">${itemsHtml}</div>` +
      subNote +
      `</div>`;
  }

  function mergedOpsAndBondsSlideHTML(opBlocks, subPageObj, review, draft, theme) {
    return `<article class="g-card card-ops-merged" style="${themeStyle(theme)};gap:11px;padding:20px 24px 18px">` +
      renderOperatorBlocksHTML(opBlocks, draft) +
      `<div class="e-rule"></div>` +
      renderSubBondPageSectionHTML(subPageObj, review, draft, false) +
      `</article>`;
  }

  function operatorsOnlySlideHTML(opBlocks, draft, theme) {
    return `<article class="g-card is-spacious" style="${themeStyle(theme)}">` +
      renderOperatorBlocksHTML(opBlocks, draft) +
      `</article>`;
  }

  function subBondsOnlySlideHTML(subPageObj, review, draft, theme) {
    return `<article class="g-card is-spacious" style="${themeStyle(theme)}">` +
      renderSubBondPageSectionHTML(subPageObj, review, draft, true) +
      `</article>`;
  }

  // ==================== 道中实机：无抓包流水账日志；精简三合一 vs 深度单页 ====================
  function compactStagesSlideHTML(review, draft, stageItems, mediaCache, theme) {
    const rowsHtml = stageItems.map(({ hKey, phaseLabel, rd, note }) => {
      const rCfg = draft.rounds[rd.round] || {};
      const rVis = rCfg.visual || { mode: 'video', crop: 'battle' };
      const shotHtml = renderShotHTML(mediaCache?.get(`r${rd.round}`), rVis, '', 'round');
      const st = rd.preBattleState;
      const ops = (st.board || [])
        .slice()
        .sort((a, b) => (b.lv || 0) - (a.lv || 0) || Number(Boolean(b.star)) - Number(Boolean(a.star)))
        .slice(0, 10)
        .map((u) => ({ name: u.n, av: u.av || '', tier: u.lv || 0, elite: Boolean(u.star), equips: (u.eqn || []).filter((e) => e && !e.startsWith('#')) }));
      const bonds = (rd.summary.peakBonds?.length ? rd.summary.peakBonds : rd.summary.activeBonds || []).slice(0, 4);
      const pTxt = resolveHeading(draft, hKey, phaseLabel);

      return `<div class="e-stg-row">` +
        `<div>${shotHtml}</div>` +
        `<div class="e-stg-info">` +
          `<div class="e-stg-hd">` +
            (pTxt ? `<span class="e-stg-phase" data-hkey="${esc(hKey)}">${richTextHTML(pTxt)}</span>` : '') +
            `<span class="e-stg-rd">R${rd.round}</span><span class="e-stg-sub">${rd.summary.term ?? '—'}本</span>` +
          `</div>` +
          (ops.length ? `<div class="e-stg-ops">${ops.map((o) => opSquareHTML(o, true)).join('')}</div>` : '') +
          (bonds.length
            ? `<div class="e-stg-bonds">${bonds.map((b) =>
                `<span class="e-bond-inline"><i class="k-bond-ico" style="--icon:url('${bondUrl(b.id)}')"></i>${esc(b.name)}${b.stackCount != null ? ` <b>${b.stackCount}</b>` : ''}</span>`,
              ).join('')}</div>`
            : '') +
          (note ? `<div class="e-stg-note">${richTextHTML(note)}</div>` : '') +
        `</div>` +
      `</div>`;
    }).join('');

    return `<article class="g-card card-stages-compact" style="${themeStyle(theme)}">` +
      h1HTML(draft, 'stagesCompact', HEADING_DEFAULTS.stagesCompact) +
      `<div class="e-stages-compact">${rowsHtml}</div>` +
      `</article>`;
  }

  function singleStageSlideHTML(review, draft, rd, stageInfo, terrainMap, routeData, mediaCache, theme) {
    const rCfg = draft.rounds[rd.round] || {};
    const st = rd.preBattleState;
    const isFullBoss = Boolean(rd.isBoss && rCfg.fullBoss);
    const rVis = rCfg.visual || { mode: 'board', crop: 'battle' };
    const useShot = rVis.mode === 'video' || rVis.mode === 'image';
    const shotBadge = rVis.mode === 'video' && rVis.absMs != null
      ? `R${rd.round} · ${fmtClock(Math.max(0, rVis.absMs - review.meta.t0))}`
      : `R${rd.round}`;
    const visualHtml = useShot
      ? renderShotHTML(mediaCache?.get(`r${rd.round}`), rVis, shotBadge, 'round')
      : renderBoardHTML(st, terrainMap, routeData, { fullBoss: isFullBoss, showRoutes: draft.showRoutes !== false });

    const ops = (st.board || [])
      .slice()
      .sort((a, b) => (b.lv || 0) - (a.lv || 0) || Number(Boolean(b.star)) - Number(Boolean(a.star)))
      .slice(0, 10)
      .map((u) => ({ name: u.n, av: u.av || '', tier: u.lv || 0, elite: Boolean(u.star), equips: (u.eqn || []).filter((e) => e && !e.startsWith('#')) }));
    const bonds = (rd.summary.peakBonds?.length ? rd.summary.peakBonds : rd.summary.activeBonds || []).slice(0, 5);

    const enemies = (st.wave?.enemies || []).slice(0, 5);
    const bounty = st.bounty;
    const enemyChips = [
      ...(bounty ? [`<span class="e-enemy-chip bounty">${bounty.enemyId ? `<img src="${enemyUrl(bounty.enemyId)}" alt="" onerror="this.remove()">` : ''}悬赏·${esc(bounty.name)} +${bounty.count}</span>`] : []),
      ...enemies.map((e) => `<span class="e-enemy-chip"><img src="${enemyUrl(e.id)}" alt="" onerror="this.remove()">${esc(e.name)} <b>×${e.count}</b></span>`),
    ].join('');

    const stageNote = (stageInfo?.note || rCfg.note || '').trim();
    const hKey = stageInfo?.hKey || `roundTitle_${rd.round}`;
    const defaultSingleTitle = `${stageInfo?.label || `R${rd.round} 实机`} · R${rd.round}${rd.summary.term ? `（${rd.summary.term}本）` : ''}`;
    const customStageTitle = draft?.headings?.[hKey];
    const resolvedSingleTitle = typeof customStageTitle === 'string'
      ? (customStageTitle.trim() && customStageTitle.trim() === HEADING_DEFAULTS[hKey]
          ? defaultSingleTitle
          : customStageTitle.trim())
      : defaultSingleTitle;

    return `<article class="g-card card-stage" style="${themeStyle(theme)}">` +
      (resolvedSingleTitle ? `<div class="e-h1"><span class="e-h1-t" data-hkey="${esc(hKey)}">${richTextHTML(resolvedSingleTitle)}</span></div>` : '') +
      visualHtml +
      (ops.length
        ? `<div>${h2HTML(draft, 'stageSquad', HEADING_DEFAULTS.stageSquad)}` +
            `<div class="e-tl-ops${ops.length >= 9 ? ' ops-many' : ''}" style="margin-bottom:6px">${ops.map((o) => opSquareHTML(o, true)).join('')}</div>` +
            `<div class="e-tl-bonds">${bonds.map((b) => `<span class="e-bond-inline"><i class="k-bond-ico" style="--icon:url('${bondUrl(b.id)}')"></i>${esc(b.name)}${b.stackCount != null ? ` <b>${b.stackCount}</b>` : ` ${roman(b.tier)}`}</span>`).join('')}</div>` +
          `</div>`
        : '') +
      (enemyChips ? `<div>${h2HTML(draft, 'stageEnemies', HEADING_DEFAULTS.stageEnemies)}<div class="e-stage-enemies">${enemyChips}</div></div>` : '') +
      (stageNote ? `<div class="e-prose">${richTextHTML(stageNote)}</div>` : '') +
      `</article>`;
  }

  // ==================== Boss 实机与播报 ====================
  function bossReportSlideHTML(review, draft, terrainMap, routeData, mediaCache, theme) {
    const focusNo = draft.bossRound ?? review.bossFocusRound;
    const focusRound = (focusNo != null ? review.rounds.find((r) => r.round === focusNo) : null)
      || review.rounds.filter((r) => r.isBoss).at(-1)
      || review.rounds.at(-1);
    const dmgRound = focusRound
      ? (review.damage.find((d) => d.round === focusRound.round) || null)
      : (review.damage.at(-1) || null);

    const bVis = draft.bossVisual || { mode: 'video', crop: 'battle' };
    const useShot = bVis.mode === 'video' || bVis.mode === 'image';

    const mainVisualHtml = useShot
      ? renderShotHTML(mediaCache?.get('boss'), bVis, '', 'boss')
      : (focusRound ? renderBoardHTML(focusRound.preBattleState, terrainMap, routeData, { fullBoss: true, showRoutes: draft.showRoutes !== false }) : '');

    const bcVis = draft.bossBroadcastVisual || { mode: 'same', imagePath: '' };
    const bcMedia = bcVis.mode === 'image'
      ? mediaCache?.get('bossBroadcast')
      : (bcVis.mode === 'video'
          ? mediaCache?.get('bossBroadcast')
          : (mediaCache?.get('boss')?.url ? mediaCache.get('boss') : mediaCache?.get('bossBroadcast')));
    const bcCropCls = bcVis.mode === 'image' ? 'crop-full' : 'crop-boss-panel';
    const broadcastPanelHtml =
      `<div class="k-boss-broadcast-wrap">` +
        `<div class="k-boss-broadcast-crop">` +
          (bcMedia?.url ? `<img class="${bcCropCls}" src="${bcMedia.url}" alt="">` : '') +
        `</div>` +
      `</div>`;

    let rightDmgHtml = '';
    if (dmgRound) {
      const mySeat = review.meta.mySeat;
      const sorted = [...(dmgRound.players || [])].filter((p) => p.damage != null).sort((a, b) => (b.damage || 0) - (a.damage || 0));
      const totalDmg = sorted.reduce((s, p) => s + (p.damage || 0), 0);
      const myIdx = sorted.findIndex((p) => p.seat === mySeat);
      const myP = sorted[myIdx] || null;
      const share = myP && totalDmg > 0 ? ((myP.damage / totalDmg) * 100).toFixed(1) : null;
      const topOps = (dmgRound.operators || [])
        .filter((o) => (mySeat == null || o.seat === mySeat) && o.name && o.name !== '无来源干员' && o.name !== '其他来源' && o.damage > 0)
        .sort((a, b) => b.damage - a.damage)
        .slice(0, 3);
      const avByName = new Map((review.operators || []).map((o) => [o.name, o.av]));
      for (const co of (review.operatorCatalog || [])) {
        if (!avByName.has(co.name) && co.av) avByName.set(co.name, co.av);
      }

      const defaultRankTxt = myP ? `我方 #${myIdx + 1} · ${fmtDmg(myP.damage)}${share ? `（${share}%）` : ''}` : `R${dmgRound.round} 输出统计`;
      const rankTxt = resolveHeading(draft, 'bossRank', defaultRankTxt);

      rightDmgHtml =
        `<div class="k-boss-right">` +
          (rankTxt ? `<div class="k-boss-rank-line"><span class="k-boss-rank-main" data-hkey="bossRank">${richTextHTML(rankTxt)}</span></div>` : '') +
          (topOps.length
            ? `<div class="k-boss-top-ops">${topOps.map((o) => {
                const av = o.avatar || avByName.get(o.name) || '';
                return `<span class="k-boss-op-it">${av ? `<img src="${avatarUrl(av)}" alt="" onerror="this.remove()">` : ''}${esc(o.name)} <b>${fmtDmg(o.damage)}</b></span>`;
              }).join('')}</div>`
            : '') +
          renderDamageChartHTML(dmgRound, mySeat, theme) +
        `</div>`;
    }

    const peakBonds = (focusRound?.summary?.peakBonds || focusRound?.summary?.activeBonds || []).slice(0, 5);
    const peaksHtml = peakBonds.length
      ? `<div class="e-boss-peaks">${peakBonds.map((b) =>
          `<span class="e-bond-inline"><i class="k-bond-ico" style="--icon:url('${bondUrl(b.id)}')"></i>${esc(b.name)}${b.stackCount != null ? ` <b>${b.stackCount}</b>` : ` ${roman(b.tier)}`}</span>`,
        ).join('')}</div>`
      : '';

    const bossNote = (draft.bossNote || '').trim();
    const defaultBossTitle = `R${focusRound?.round || 15} Boss 实机与伤害播报`;

    return `<article class="g-card card-boss" style="${themeStyle(theme)}">` +
      h1HTML(draft, 'bossMain', defaultBossTitle) +
      mainVisualHtml +
      `<div class="k-boss-dual">${broadcastPanelHtml}${rightDmgHtml}</div>` +
      peaksHtml +
      (bossNote ? `<div class="e-prose">${richTextHTML(bossNote)}</div>` : '') +
      `</article>`;
  }

  // ==================== 注意要点（仅在用户填写了实际内容时成页） ====================
  function tipsSlideHTML(review, draft, theme) {
    const rawTips = draft.tips || [];
    const tips = [];
    rawTips.forEach((t, rawIdx) => {
      if (String(t.text || '').trim() && tips.length < 7) tips.push({ t, rawIdx });
    });
    const closingNote = (draft.closingCta || '').trim();
    return `<article class="g-card card-tips" style="${themeStyle(theme)}">` +
      h1HTML(draft, 'tipsMain', HEADING_DEFAULTS.tipsMain) +
      `<div class="e-tips-flow">${tips.map(({ t, rawIdx }) => {
        const head = String(t.tag ?? '').trim();
        return `<div class="e-tip-item">` +
          (head ? `<div class="e-tip-head" data-tip-idx="${rawIdx}">${richTextHTML(head)}</div>` : '') +
          `<div class="e-tip-body">${richTextHTML(t.text.trim())}</div>` +
        `</div>`;
      }).join('')}</div>` +
      (closingNote ? `<div class="e-prose" style="margin-top:8px">${richTextHTML(closingNote)}</div>` : '') +
      `</article>`;
  }

  // ==================== 自适应套图组装（填得少=5~6张高密度精简版，选得多/写得深=自动拆多页） ====================
  function buildSlides(review, draft, terrainMap, routeData, mediaCache, extraData = {}) {
    const theme = resolveTheme(review, draft);
    const pages = draft.pages || {};
    const allowCompact = draft.compactMerge !== false;
    const rawSlides = [];

    // 1. 封面
    if (pages.cover !== false) {
      rawSlides.push({
        id: 'cover',
        tabLabel: '封面',
        filename: '封面',
        kind: 'cover',
        html: coverSlideHTML(review, draft, terrainMap, routeData, mediaCache, theme),
      });
    }

    // 2. 战绩与叠层
    if (pages.proof !== false) {
      rawSlides.push({
        id: 'proof',
        tabLabel: '战绩叠层',
        filename: '战绩与多局叠层',
        kind: 'proof',
        html: proofSlideHTML(review, draft, mediaCache, extraData, theme),
      });
    }

    // 3. 思路与升本（自然从上往下排；若总体思路写得很长超过单页高度，自动拆成两页）
    if (pages.strategy !== false) {
      const noteLines = estimateLines(draft.strategyNote);
      const stepCount = Math.min((draft.upgradeSteps || []).length, 6);
      const needDense = (stepCount >= 5 && noteLines >= 2) || noteLines >= 6;
      const needSplit = stepCount > 0 && (noteLines >= 9 || (stepCount >= 5 && noteLines >= 6));
      if (needSplit) {
        rawSlides.push({
          id: 'strategy',
          tabLabel: '总体思路',
          filename: '总体思路',
          kind: 'strategy-only',
          html: strategyOnlySlideHTML(review, draft, theme),
        });
        rawSlides.push({
          id: 'upgrade',
          tabLabel: '升本阵容',
          filename: '升本节点阵容',
          kind: 'upgrade-only',
          html: upgradeOnlySlideHTML(review, draft, theme),
        });
      } else {
        rawSlides.push({
          id: 'strategy',
          tabLabel: '思路升本',
          filename: '总体思路与升本',
          kind: 'strategy',
          html: strategySlideHTML(review, draft, theme, needDense),
        });
      }
    }

    // 4. 关键干员 + 外援小盟约（精简时合为一页；选多或写长评时自动拆页，绝不吞掉已选干员/盟约）
    const checkedOps = resolveCheckedOperators(review, draft);
    const opPaginated = pages.operators !== false ? paginateOperatorBlocks(review, draft) : { pages: [], compactEstH: 0 };
    const subPaginated = pages.subBonds !== false ? paginateSubBondBlocks(review, draft) : { pages: [], compactEstH: 0, maxOpsInItem: 0 };
    const wantOps = opPaginated.pages.length > 0;
    const wantSubs = subPaginated.pages.length > 0;

    const canMergeOpsAndSubs = wantOps
      && wantSubs
      && allowCompact
      && opPaginated.pages.length === 1
      && subPaginated.pages.length === 1
      && checkedOps.length <= 6
      && subPaginated.pages[0].entries.length <= 4
      && subPaginated.maxOpsInItem <= 5
      && (opPaginated.compactEstH + subPaginated.compactEstH + 22) <= 640;

    if (canMergeOpsAndSubs) {
      rawSlides.push({
        id: 'operators',
        aliases: ['subBonds'],
        tabLabel: '干员与盟约',
        filename: '关键干员与小盟约',
        kind: 'operators-merged',
        html: mergedOpsAndBondsSlideHTML(opPaginated.pages[0], subPaginated.pages[0], review, draft, theme),
      });
    } else {
      if (wantOps) {
        const totalOpPages = opPaginated.pages.length;
        opPaginated.pages.forEach((opBlocks, idx) => {
          rawSlides.push({
            id: idx === 0 ? 'operators' : `operators-${idx + 1}`,
            tabLabel: totalOpPages > 1 ? `关键干员 ${idx + 1}/${totalOpPages}` : '关键干员',
            filename: totalOpPages > 1 ? `关键干员与特质_${idx + 1}` : '关键干员与特质',
            kind: 'operators',
            html: operatorsOnlySlideHTML(opBlocks, draft, theme),
          });
        });
      }
      if (wantSubs) {
        const totalSubPages = subPaginated.pages.length;
        subPaginated.pages.forEach((subPageObj, idx) => {
          rawSlides.push({
            id: idx === 0 ? 'subBonds' : `subBonds-${idx + 1}`,
            tabLabel: totalSubPages > 1 ? `小盟约 ${idx + 1}/${totalSubPages}` : '小盟约',
            filename: totalSubPages > 1 ? `小盟约搭配_${idx + 1}` : '小盟约搭配',
            kind: 'subBonds',
            html: subBondsOnlySlideHTML(subPageObj, review, draft, theme),
          });
        });
      }
    }

    // 5. 道中前 / 中 / 后期实机（未写长评且均用实机图时，三段紧凑合为一页；写了详细点评或切战术图时自动拆开）
    const stageDefs = [
      { key: 'early', hKey: 'stageEarly', flag: pages.early !== false, phaseLabel: '前期', label: '道中前期实机', file: '道中前期' },
      { key: 'mid',   hKey: 'stageMid',   flag: pages.mid !== false,   phaseLabel: '中期', label: '道中中期实机', file: '道中中期' },
      { key: 'late',  hKey: 'stageLate',  flag: pages.late !== false,  phaseLabel: '后期', label: '道中后期实机', file: '道中后期' },
    ];
    const activeStages = [];
    for (const sd of stageDefs) {
      if (!sd.flag) continue;
      const rNo = draft.stages?.[sd.key]?.round;
      const rd = review.rounds.find((r) => r.round === rNo);
      if (rd) {
        const note = (draft.stages?.[sd.key]?.note || draft.rounds?.[rd.round]?.note || '').trim();
        activeStages.push({ ...sd, rd, note });
      }
    }

    const canCompactStages = allowCompact
      && activeStages.length >= 2
      && activeStages.length <= 3
      && (draft.extraRounds || []).length === 0
      && activeStages.every((it) => {
        const rCfg = draft.rounds?.[it.rd.round] || {};
        const vMode = rCfg.visual?.mode || 'video';
        return (vMode === 'video' || vMode === 'image') && it.note.length <= 20;
      });

    if (canCompactStages) {
      rawSlides.push({
        id: 'stages',
        aliases: ['stage-early', 'stage-mid', 'stage-late'],
        tabLabel: `道中实机 (${activeStages.map((s) => `R${s.rd.round}`).join('/')})`,
        filename: '道中前中后期实机',
        kind: 'stages-compact',
        rd: activeStages[0].rd,
        html: compactStagesSlideHTML(review, draft, activeStages, mediaCache, theme),
      });
    } else {
      for (const stg of activeStages) {
        rawSlides.push({
          id: `stage-${stg.key}`,
          tabLabel: `${stg.phaseLabel} R${stg.rd.round}`,
          filename: `${stg.file}_R${String(stg.rd.round).padStart(2, '0')}`,
          kind: 'stage',
          rd: stg.rd,
          html: singleStageSlideHTML(review, draft, stg.rd, stg, terrainMap, routeData, mediaCache, theme),
        });
      }
      const usedStageRounds = new Set(activeStages.map((s) => s.rd.round));
      for (const rNo of (draft.extraRounds || [])) {
        if (usedStageRounds.has(rNo)) continue;
        const rd = review.rounds.find((r) => r.round === rNo);
        if (rd) {
          rawSlides.push({
            id: `r${rd.round}`,
            tabLabel: `增补 R${rd.round}`,
            filename: `增补_R${String(rd.round).padStart(2, '0')}`,
            kind: 'stage',
            rd,
            html: singleStageSlideHTML(review, draft, rd, { hKey: `roundTitle_${rd.round}`, label: '道中实机', note: draft.rounds?.[rd.round]?.note || '' }, terrainMap, routeData, mediaCache, theme),
          });
        }
      }
    }

    // 6. Boss 实机与播报
    if (pages.boss !== false && (review.damage.length || review.rounds.some((r) => r.isBoss))) {
      const bNo = draft.bossRound ?? review.bossFocusRound ?? 15;
      rawSlides.push({
        id: 'boss',
        tabLabel: `Boss R${bNo}`,
        filename: `Boss播报_R${bNo}`,
        kind: 'boss',
        html: bossReportSlideHTML(review, draft, terrainMap, routeData, mediaCache, theme),
      });
    }

    // 7. 注意要点（仅在用户写了真实内容时才生成页面，绝不塞空壳或 AI 套话页）
    const nonEmptyTips = (draft.tips || []).filter((t) => String(t.text || '').trim());
    if (pages.tips !== false && (nonEmptyTips.length > 0 || (draft.closingCta || '').trim())) {
      rawSlides.push({
        id: 'tips',
        tabLabel: '注意要点',
        filename: '注意要点',
        kind: 'tips',
        html: tipsSlideHTML(review, draft, theme),
      });
    }

    return rawSlides.map((sp, idx) => ({
      ...sp,
      index: idx + 1,
      filename: `${String(idx + 1).padStart(2, '0')}_${sp.filename}`,
    }));
  }

  // ==================== 文案与视频计划 ====================
  const stripMdBold = (s) => String(s || '').replace(/\*\*([^*]+)\*\*/g, '$1');
  const plainTitle = (s) => stripMdBold(s).replace(/\s*\|\s*/g, ' · ').replace(/\r?\n+/g, ' ');

  function buildMarkdown(review, draft) {
    const m = review.meta;
    const lines = [];
    lines.push(`# ${plainTitle(draft.title.trim()) || `${m.modeName} 流派攻略`}`);
    lines.push('');
    if (draft.subtitle.trim()) { lines.push(`> ${stripMdBold(draft.subtitle.trim())}`); lines.push(''); }
    const bonds = review.finalBonds.filter((b) => b.active).map((b) =>
      `${b.name}${roman(b.tier)}${b.stack && b.stackCount != null ? `(${b.stackCount}层)` : ''}`,
    );
    if (review.strategy) lines.push(`- **策略**：${review.strategy.band || review.strategy.name}${review.strategy.band && review.strategy.name ? ` · ${review.strategy.name}` : ''}`);
    const roundLabel = m.cleared
      ? (m.secretFailed ? `R${m.maxRound} 通关（隐秘未通过）` : `R${m.maxRound} 通关`)
      : `R${m.maxRound}`;
    lines.push(`- **对局**：${m.modeName}${m.mapCode ? ` · ${m.mapCode}` : ''} · ${roundLabel}`);
    if (bonds.length) lines.push(`- **盟约**：${bonds.join(' / ')}`);
    lines.push('');

    if (draft.strategyNote?.trim() || draft.upgradeSteps?.length) {
      lines.push(`## ${stripMdBold(resolveHeading(draft, 'strategyMain')) || '总体思路与升本节奏'}`);
      if (draft.strategyNote?.trim()) lines.push(draft.strategyNote.trim());
      if (draft.upgradeSteps?.length) {
        lines.push(`- **${stripMdBold(resolveHeading(draft, 'upgradeTimeline')) || '升本节点'}**：${draft.upgradeSteps.map((s) => `R${s.round}升${s.term}本${s.note ? `（${stripMdBold(s.note)}）` : ''}`).join(' → ')}`);
      }
      lines.push('');
    }
    const ops = resolveCheckedOperators(review, draft);
    if (ops.length) {
      lines.push(`## ${stripMdBold(resolveHeading(draft, 'operatorsMain')) || '关键干员'}`);
      for (const op of ops) {
        const cfg = draft.operators[op.name] || {};
        const eq = op.equips.length ? `（${op.equips.join('、')}）` : '';
        const note = cfg.note?.trim() ? ` — ${cfg.note.trim()}` : '';
        lines.push(`- **${op.name}${op.elite ? '★' : ''}**${eq}${note}`);
      }
      lines.push('');
    }
    const catalogById = new Map((review.covenantCatalog || []).map((c) => [c.id, c]));
    const pickedSubs = (draft.subBonds || []).filter((s) => s.enabled && catalogById.has(s.id));
    if (pickedSubs.length) {
      lines.push(`## ${stripMdBold(resolveHeading(draft, 'subBondsMain')) || '附属盟约搭配'}`);
      for (const s of pickedSubs) {
        const def = catalogById.get(s.id);
        const opTxt = s.ops?.length ? `（${s.ops.join('、')}）` : '';
        const nTxt = s.note?.trim() ? ` — ${s.note.trim()}` : '';
        lines.push(`- **${def.name}**${opTxt}${nTxt}`);
      }
      lines.push('');
    }
    const focusNo = draft.bossRound ?? review.bossFocusRound;
    const focusDmg = focusNo != null ? review.damage.find((d) => d.round === focusNo) : review.damage.at(-1);
    if (focusDmg) {
      const activeP = focusDmg.players.filter((p) => p.damage != null);
      lines.push(`## ${stripMdBold(resolveHeading(draft, 'bossMain', `R${focusDmg.round} Boss 播报`)) || `R${focusDmg.round} Boss 播报`}`);
      const my = focusDmg.players.find((p) => p.seat === m.mySeat)?.damage ?? null;
      lines.push(`- 我方 ${fmtDmg(my)}（全队：${(activeP.length ? activeP : focusDmg.players).map((p) => `${p.seat}P ${fmtDmg(p.damage)}`).join(' / ')}）`);
      if (draft.bossNote?.trim()) lines.push(draft.bossNote.trim());
      lines.push('');
    }
    const tips = (draft.tips || []).filter((t) => String(t.text || '').trim());
    if (tips.length) {
      lines.push(`## ${stripMdBold(resolveHeading(draft, 'tipsMain')) || '注意要点'}`);
      for (const t of tips) lines.push(`- ${t.tag ? `[${t.tag}] ` : ''}${t.text.trim()}`);
      lines.push('');
    }
    const stratTag = review.strategy?.band ? review.strategy.band.replace(/[“”"]/g, '') : '';
    const tags = ['#明日方舟', '#卫戍协议', ...(stratTag ? [`#${stratTag}`] : []), ...(bonds.slice(0, 2).map((b) => `#${b.replace(/[IⅡV\d()层]+/g, '')}`))];
    lines.push(tags.join(' '));
    return lines.join('\n');
  }

  function buildXiaohongshuText(review, draft) {
    const m = review.meta;
    const lines = [];
    lines.push(plainTitle(draft.title.trim()) || `${m.modeName} 流派攻略`);
    if (draft.subtitle.trim()) { lines.push(''); lines.push(stripMdBold(draft.subtitle.trim())); }
    const bonds = review.finalBonds.filter((b) => b.active).map((b) =>
      `${b.name}${roman(b.tier)}${b.stack && b.stackCount != null ? `(${b.stackCount}层)` : ''}`,
    );
    lines.push('');
    if (review.strategy) lines.push(`策略：${review.strategy.band || review.strategy.name}${review.strategy.band && review.strategy.name ? ` · ${review.strategy.name}` : ''}`);
    if (bonds.length) lines.push(`盟约：${bonds.join(' / ')}`);
    if (draft.upgradeSteps?.length) lines.push(`升本：${draft.upgradeSteps.map((s) => `R${s.round}升${s.term}本`).join(' → ')}`);

    if (draft.strategyNote?.trim()) { lines.push(''); lines.push('【总体思路】'); lines.push(stripMdBold(draft.strategyNote.trim())); }
    const ops = resolveCheckedOperators(review, draft);
    if (ops.length) {
      lines.push('');
      lines.push('【关键干员】');
      for (const op of ops) {
        const cfg = draft.operators[op.name] || {};
        const eq = op.equips.length ? `（${op.equips.join('、')}）` : '';
        const note = cfg.note?.trim() ? `：${stripMdBold(cfg.note.trim())}` : '';
        lines.push(`- ${op.name}${op.elite ? '★' : ''}${eq}${note}`);
      }
    }
    const catalogById = new Map((review.covenantCatalog || []).map((c) => [c.id, c]));
    const pickedSubs = (draft.subBonds || []).filter((s) => s.enabled && catalogById.has(s.id));
    if (pickedSubs.length) {
      lines.push('');
      lines.push('【附属盟约】');
      for (const s of pickedSubs) {
        const def = catalogById.get(s.id);
        const opTxt = s.ops?.length ? `（${s.ops.join('/')}）` : '';
        const nTxt = s.note?.trim() ? `：${stripMdBold(s.note.trim())}` : '';
        lines.push(`- ${def.name}${opTxt}${nTxt}`);
      }
    }
    const focusNo = draft.bossRound ?? review.bossFocusRound;
    const focusDmg = focusNo != null ? review.damage.find((d) => d.round === focusNo) : review.damage.at(-1);
    if (focusDmg) {
      lines.push('');
      const activeP = focusDmg.players.filter((p) => p.damage != null);
      const me = focusDmg.players.find((p) => p.seat === m.mySeat);
      lines.push(`R${focusDmg.round} Boss 输出：我方 ${fmtDmg(me?.damage ?? null)}（${(activeP.length ? activeP : focusDmg.players).map((p) => `${p.seat}P ${fmtDmg(p.damage)}`).join(' / ')}）`);
    }
    const tips = (draft.tips || []).filter((t) => String(t.text || '').trim());
    if (tips.length) {
      lines.push('');
      lines.push('【注意要点】');
      tips.forEach((t, i) => lines.push(`${i + 1}. [${t.tag}] ${stripMdBold(t.text.trim())}`));
    }
    if (draft.closingCta?.trim()) { lines.push(''); lines.push(stripMdBold(draft.closingCta.trim())); }
    lines.push('');
    const stratTag = review.strategy?.band ? review.strategy.band.replace(/[“”"]/g, '') : '';
    const tags = ['#明日方舟', '#卫戍协议', ...(stratTag ? [`#${stratTag}`] : []), ...(bonds.slice(0, 2).map((b) => `#${b.replace(/[IⅡV\d()层]+/g, '')}`))];
    lines.push(tags.join(' '));
    return lines.join('\n');
  }

  function renderMarkdownPreviewHTML(md) {
    const inline = (raw) => {
      let s = esc(raw);
      s = s.replace(/`([^`]+)`/g, '<code>$1</code>');
      s = s.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
      s = s.replace(/(^|\s)(#[\u4e00-\u9fa5A-Za-z0-9_+-]+)/g, '$1<span class="mdp-tag">$2</span>');
      return s;
    };
    const out = [];
    let inList = false;
    const closeList = () => { if (inList) { out.push('</ul>'); inList = false; } };
    for (const rawLine of String(md || '').split(/\r?\n/)) {
      const line = rawLine.trim();
      if (!line) { closeList(); continue; }
      const h3 = /^###\s+(.+)$/.exec(line); if (h3) { closeList(); out.push(`<h3>${inline(h3[1])}</h3>`); continue; }
      const h2 = /^##\s+(.+)$/.exec(line); if (h2) { closeList(); out.push(`<h2>${inline(h2[1])}</h2>`); continue; }
      const h1 = /^#\s+(.+)$/.exec(line); if (h1) { closeList(); out.push(`<h1>${inline(h1[1])}</h1>`); continue; }
      const bq = /^>\s*(.+)$/.exec(line); if (bq) { closeList(); out.push(`<blockquote>${inline(bq[1])}</blockquote>`); continue; }
      const li = /^[-*]\s+(.+)$/.exec(line);
      if (li) { if (!inList) { out.push('<ul>'); inList = true; } out.push(`<li>${inline(li[1])}</li>`); continue; }
      closeList();
      out.push(`<p>${inline(line)}</p>`);
    }
    closeList();
    return out.join('\n') || '<p class="dim">暂无内容</p>';
  }

  function buildGuidePlan(review, draft, slides) {
    const packVisual = (v) => {
      if (!v || v.mode === 'board') return { mode: 'board' };
      return {
        mode: v.mode,
        crop: v.crop || 'battle',
        ...(v.mode === 'video' && v.absMs != null
          ? { absMs: v.absMs, relMs: Math.max(0, Math.round(v.absMs - review.meta.t0)) }
          : {}),
        ...(v.mode === 'image' && v.imagePath ? { imagePath: v.imagePath } : {}),
      };
    };
    return {
      schema: 4,
      generatedAt: new Date().toISOString(),
      record: {
        file: review.meta.file,
        name: review.meta.name,
        t0: review.meta.t0,
        durationMs: review.meta.durationMs,
        videoFile: review.meta.videoFile,
        modeId: review.meta.modeId,
        modeName: review.meta.modeName,
        mapId: review.meta.mapId,
        mapCode: review.meta.mapCode,
      },
      guide: {
        themeKey: draft.themeKey || 'auto',
        compactMerge: draft.compactMerge !== false,
        headings: draft.headings || {},
        opGroups: resolveOpGroups(draft),
        title: draft.title,
        subtitle: draft.subtitle,
        coverBadge: draft.coverBadge,
        coverVisual: packVisual(draft.coverVisual),
        proofStrips: (draft.proof?.shots || []).filter((s) => s.enabled).map((s) => ({ label: s.label, ...packVisual(s) })),
        strategyNote: draft.strategyNote,
        upgradeSteps: draft.upgradeSteps,
        subBonds: (draft.subBonds || []).filter((s) => s.enabled),
        stages: draft.stages,
        bossRound: draft.bossRound,
        bossVisual: packVisual(draft.bossVisual),
        bossBroadcastVisual: draft.bossBroadcastVisual,
        bossNote: draft.bossNote,
        tips: (draft.tips || []).filter((t) => String(t.text || '').trim()),
        slides: slides.map((s) => ({ index: s.index, id: s.id, kind: s.kind, filename: `${s.filename}.png` })),
      },
    };
  }

  window.ReviewRender = {
    FACTION_THEMES,
    HEADING_DEFAULTS,
    CARRY_ROLES,
    resolveHeading,
    resolveOpGroups,
    resolveAllOperators,
    resolveCheckedOperators,
    esc,
    roman,
    fmtClock,
    fmtDmg,
    avatarUrl,
    equipUrl,
    enemyUrl,
    bondUrl,
    richTextHTML,
    collectMultiMatchPoints,
    renderBoardHTML,
    renderShotHTML,
    renderDamageChartHTML,
    buildSlides,
    buildMarkdown,
    buildXiaohongshuText,
    renderMarkdownPreviewHTML,
    buildGuidePlan,
  };
})();
