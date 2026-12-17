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
}

export interface SongDetailResponse {
  id: string;
  coverDataUrl: string | null;
  charts: ChartViewItem[];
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
