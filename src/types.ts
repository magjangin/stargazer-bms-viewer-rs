import type { ListRow } from "./SongRow";

export interface ChartSlot {
  name: string;
  difficultyLabel: string;
  bundlePath: string;
}

export interface SongEntry {
  id: string;
  title: string;
  bundlePath: string;
  charts: ChartSlot[];
  coverBundlePath: string | null;
  coverAssetName: string | null;
  audioBundlePath: string | null;
  audioAssetName: string | null;
  hasCover: boolean;
  hasAudio: boolean;
  row: ListRow;
}

export interface IndexResponse {
  gameRoot: string;
  bundleCount: number;
  totalSongs: number;
  totalCharts: number;
  durationMs: number;
  songs: SongEntry[];
}

export interface ChartViewItem {
  name: string;
  difficultyLabel: string;
  initialBpm: number;
  durationSec: number;
  laneCount: number;
  noteCount: number;
  tapCount: number;
  holdCount: number;
  bpmChangeCount: number;
  maxMeasure: number;
  channelCounts: Record<string, number>;
  bmsText: string;
  rawPreviewText: string;
  /** BMS 변환 중 생긴 경고 (겹친 이벤트 병합, BPM 테이블 초과 등) */
  bmsWarnings: string[];
}

export interface SongDetailResponse {
  id: string;
  coverDataUrl: string | null;
  charts: ChartViewItem[];
  /** 파싱에 실패한 차트별 오류 (`난이도: 사유`) */
  chartErrors: string[];
  loadMs: number;
}

export interface ExtractOptions {
  formats: string[];
  includeCover: boolean;
  includeBms: boolean;
  includeInfo: boolean;
  embedTags: boolean;
  flatLayout: boolean;
}

export interface SongExportResult {
  id: string;
  title: string;
  outputDir: string;
  exportedFiles: string[];
  bmsCount: number;
  warnings: string[];
  error: string | null;
}

export interface ExtractBatchResult {
  total: number;
  succeeded: number;
  failed: number;
  durationMs: number;
  results: SongExportResult[];
}
