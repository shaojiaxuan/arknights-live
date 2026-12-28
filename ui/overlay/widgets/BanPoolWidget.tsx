import { useEffect, useRef, useState } from 'preact/hooks';
import { BanPoolPanel, hasPagerShop3Access } from '@shared/BanPoolWidgets';
import { formatShortcutCompact } from '@engine/collapse-shortcut';
import type { ViewState } from '@shared/types';

interface Props {
  state: ViewState;
  assetsBase: string;
  active: boolean;
  unlocked: boolean;
  defaultExpanded?: boolean;
  expandShortcut?: string;
  toggleSignal: number;
}

/**
 * 赛前阶段（`OverlayPhase === 'prematch'`）悬浮挂件：
 * - 实战默认收起为左下精简入口条，按自定义展开快捷键（默认 `` ` ``，或点击入口条）展开覆盖左下被动「附加盟约」区；
 * - 预览模式（`defaultExpanded=true`）默认直接展开，便于直观检视赛前 Ban 位与电话机组合；
 * - 展开时完全不挡右侧地图 / 假想敌 / 特训敌人、上方核心盟约选组区与右下「准备就绪」；
 * - 仅在可点击按钮上声明 `data-direct-click="1"`，其余区域默认保持鼠标穿透，按 F9 解锁后可自由拖拽。
 */
export function BanPoolWidget({
  state,
  assetsBase,
  active,
  unlocked,
  defaultExpanded = false,
  expandShortcut = '`',
  toggleSignal,
}: Props) {
  const pool = state.banPool;
  const [collapsed, setCollapsed] = useState(!defaultExpanded);
  const [selectedOpt, setSelectedOpt] = useState(0);
  const prevSignalRef = useRef(toggleSignal);
  const prevPoolSigRef = useRef('');
  const prevDefaultExpandedRef = useRef(defaultExpanded);

  // 预览态与实战态切换时同步默认展开状态（含首屏收到 overlay:status 切入预览模式的瞬间）
  useEffect(() => {
    if (defaultExpanded !== prevDefaultExpandedRef.current) {
      prevDefaultExpandedRef.current = defaultExpanded;
      setCollapsed(!defaultExpanded);
    }
  }, [defaultExpanded]);

  // 新一局赛前 Ban 池到来或退出赛前阶段时，按当前模式复位展开态并重置选项索引
  const poolSig = pool
    ? pool.options.map((o) => `${o.index}:${o.bonds.map((b) => b.id).join(',')}`).join('|')
    : '';
  useEffect(() => {
    if (poolSig && poolSig !== prevPoolSigRef.current) {
      prevPoolSigRef.current = poolSig;
      setCollapsed(!defaultExpanded);
      setSelectedOpt(0);
    }
  }, [poolSig, defaultExpanded]);

  useEffect(() => {
    if (!active) {
      setCollapsed(!defaultExpanded);
    }
  }, [active, defaultExpanded]);

  // 响应自定义展开快捷键（默认 `` ` ``）切换赛前 Ban 位挂件的收起 / 展开
  useEffect(() => {
    if (toggleSignal === prevSignalRef.current) return;
    prevSignalRef.current = toggleSignal;
    if (!active || !pool) return;
    setCollapsed((prev) => !prev);
  }, [toggleSignal, active, pool]);

  if (!pool || !pool.bonds.length) return null;

  const shortShortcut = formatShortcutCompact(expandShortcut);
  if (collapsed && !unlocked) {
    return (
      <button
        type="button"
        class="ov-ban-collapsed-pill"
        data-direct-click="1"
        title={expandShortcut ? `点击或按 ${expandShortcut} 展开本局 Ban 位` : '点击展开本局 Ban 位'}
        onClick={() => setCollapsed(false)}
      >
        <span class="ov-ban-pill-dot" />
        <span>本局 Ban 位 · 剩余干员</span>
        <span class="mono ov-ban-pill-key">{shortShortcut ? `${shortShortcut} 展开 ▴` : '展开 ▴'}</span>
      </button>
    );
  }

  return (
    <div class="ov-card accent-rose ov-ban-card">
      <BanPoolPanel
        pool={pool}
        assetsBase={assetsBase}
        layout="overlay"
        selectedOptionIdx={selectedOpt}
        onSelectOption={setSelectedOpt}
        allowPagerShop3={hasPagerShop3Access(state)}
        disableTooltips={true}
        headerRight={
          <button
            type="button"
            class="ov-btn ov-ban-toggle-btn"
            data-direct-click="1"
            title={expandShortcut ? `点击或按 ${expandShortcut} 收起` : '点击收起'}
            onClick={() => setCollapsed(true)}
          >
            {shortShortcut ? <>收起 <span class="mono">{shortShortcut}</span> ▾</> : '收起 ▾'}
          </button>
        }
      />
    </div>
  );
}
