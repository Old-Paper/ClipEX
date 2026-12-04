// 职责：在多选素材的预览中按选区快照切换。
// 输入：选中 ID、已加载卡片、当前库作用域。
// 输出：预览入口与能跨分页读取卡片的导航操作。
import { useLayoutEffect, useState } from "react";
import { getAssetDetail, isAssetNotFound } from "../api/ipc";
import { notify } from "../lib/notice";
import { openQuickLook } from "../preview/engine";
import { getPreview, usePreview } from "../preview/store";
import type { AssetCardView } from "../types/generated/AssetCardView";

export function useSelectedPreview(idList: string[], items: AssetCardView[], scopeEpoch: number,
  readScope: () => { scopeEpoch: number }) {
  const [previewIds, setPreviewIds] = useState<string[]>();
  const quick = usePreview((s) => s.mode === "quicklook");
  useLayoutEffect(() => { if (!quick) setPreviewIds(undefined); }, [quick]);
  const selectedPreview = (item: AssetCardView) => {
    setPreviewIds(idList.length > 1 ? idList : undefined);
    openQuickLook(item);
  };
  function navigateSelected(delta: number) {
    const current = getPreview().card;
    if (!current || !quick || !previewIds) return false;
    const id = previewIds[previewIds.indexOf(current.asset_id) + delta];
    const loaded = items.find((item) => item.asset_id === id);
    if (loaded) openQuickLook(loaded);
    else if (id) {
      const currentPreview = () => getPreview().mode === "quicklook" && getPreview().card === current
        && readScope().scopeEpoch === scopeEpoch;
      void getAssetDetail(id).then(({ card: item, abs_path: path }) => {
        if (path !== null && currentPreview()) openQuickLook(item);
      }, (error: unknown) => {
        if (!isAssetNotFound(error) && currentPreview()) notify("无法读取所选素材", "error");
      });
    }
    return true;
  }
  return { previewIds, selectedPreview, navigateSelected };
}
