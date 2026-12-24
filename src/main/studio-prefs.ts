export interface StudioPrefs {
  autoStart: boolean;
  hideOnStart: boolean;
  /** 一局结束后自动弹出复盘；关闭时只在主界面提示 */
  autoOpen: boolean;
}
export const studioDefaults: StudioPrefs = {
  autoStart: false,
  hideOnStart: false,
  autoOpen: false,
};
export function normalizeStudioPrefs(raw: Partial<StudioPrefs>): StudioPrefs {
  return {
    autoStart: raw?.autoStart === true,
    hideOnStart: raw?.hideOnStart === true,
    autoOpen: raw?.autoOpen === true,
  };
}
