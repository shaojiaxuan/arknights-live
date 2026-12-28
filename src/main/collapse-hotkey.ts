/** 仅持有 Electron 注册成功的键。切后台、改键、移交提权进程时先注销旧键。 */
export class CollapseHotkey {
  private registered = '';

  constructor(
    private readonly register: (key: string, handler: () => void) => boolean,
    private readonly unregister: (key: string) => void,
    private readonly toggle: () => void,
  ) {}

  sync(key: string): boolean {
    if (key === this.registered) return true;
    if (this.registered) {
      const old = this.registered;
      this.registered = '';
      this.unregister(old);
    }
    if (!key) return true;
    if (!this.register(key, () => {
      if (this.registered === key) this.toggle();
    })) return false;
    this.registered = key;
    return true;
  }
}
