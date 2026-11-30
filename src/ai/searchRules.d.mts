// 职责：声明纯 AI 检索状态与请求构造函数的类型。
// 输入：生成的 IPC 契约与当前查询快照。
// 输出：编译期校验，不直接发起 IPC。
import type { AiExpansion } from "../types/generated/AiExpansion";
import type { AiSearchRequest } from "../types/generated/AiSearchRequest";
import type { AssetCardQuery } from "../types/generated/AssetCardQuery";

export function expansionTerms(expansion: AiExpansion | null | undefined): string[];
export function removeExpansionTerm(expansion: AiExpansion | null, term: string): AiExpansion | null;
export function searchReasonText(reasons: readonly string[] | undefined): string;

type SearchDraft = { scopeEpoch: number; draft: string };
type SearchSnapshot = SearchDraft & { revision: number; filterKey: string; category: string | null; mood: string | null };
export function usesLocalAi(text: string | null | undefined, category: string | null, mood: string | null): boolean;
export function semanticSort<T extends Pick<AssetCardQuery, "sort_field" | "sort_dir">>(query: T, sortExplicit: boolean): T;
export function makeLocalSearchRequest(query: AssetCardQuery, category: string | null, mood: string | null, expansion: AiExpansion | null): AiSearchRequest;
export function makeSemanticSearchRequest(query: AssetCardQuery, category: string | null, mood: string | null): AiSearchRequest;
export function isCurrentSearch(captured: SearchSnapshot, current: SearchSnapshot | null): boolean;
export function canReuseExpansion(search: SearchDraft | null, scopeEpoch: number, draft: string): boolean;
