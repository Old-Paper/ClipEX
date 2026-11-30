// 职责：纯文件名拆分、Windows 文件名校验与慢点判定。
// 输入：窗口中已有的文件名、用户输入的主名、点击时间与连击数。
// 输出：固定扩展名、中文输入提示及是否可以原位编辑。
export function splitAssetName(name: string) {
  const index = name.lastIndexOf(".");
  return index > 0 ? { stem: name.slice(0, index), extension: name.slice(index) } : { stem: name, extension: "" };
}

export function assetNameError(stem: string, extension: string): string | null {
  if (!stem.trim()) return "请输入文件名。";
  const name = stem + extension;
  if (/[<>:"/\\|?*\p{Cc}]/u.test(stem) || /[ .]$/.test(stem) || name.length > 255) {
    return "文件名含非法字符、尾随点或空格，或长度超过 255。";
  }
  const device = /^(?:CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|(?:COM|LPT)[1-9¹²³])$/i;
  if (device.test(stem.split(".")[0].trimEnd()) || /^\.(?:clipex_trash)$/i.test(name)
    || /^(?:\$recycle\.bin|system volume information)$/i.test(name)) return "不能使用系统保留的文件名。";
  if (!extension && splitAssetName(stem).extension) return "原文件没有扩展名，不能在改名时新增扩展名。";
  return null;
}

// Chromium click.detail honors the platform's double-click timing; the delay also
// prevents edits after two quick single clicks on separate parts of a card.
export function mayRenameOnClick(detail: number, elapsed: number) {
  return detail === 1 && elapsed > 500;
}
