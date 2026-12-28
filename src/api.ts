import { invoke } from '@tauri-apps/api/core';

export type Bubble = { id: string; rect: number[]; excluded?: boolean; manualRegion?: boolean; hasAppliedMask?: boolean; predictionRect: number[] | null; containerPixels: number; confidence: number | null; source: string; review: string; kind: string; cleaning: string; message: string; textRegions: number[][]; shape?: 'rect' | 'rounded'; cornerRadius?: number };
export type OCRProposal = { status: string; raw_text: string; edited_text: string; confidence: number | null; provider: string; model_id: string; device: string; warnings?: string[] };
export type TextRegion = { id: string; rect: number[]; text: string; bubbleId: string | null; origin?: string | null; sourceEdited?: boolean; kind: string; direction: 'unspecified' | 'ltr' | 'rtl' | 'vertical'; ocr: OCRProposal | null; shape?: 'rect' | 'rounded'; cornerRadius?: number };
export type DetectionMode = 'bubble' | 'text';
export type DialogueStyle = { italic?: boolean; line_height?: number; letter_spacing?: number; vertical_offset?: number; rotation?: number; auto_width?: boolean; stroke_width?: number; stroke_color?: string; vertical_text?: boolean };
export type PageComposition = { artwork?: 'working' | 'original' | 'hidden'; artwork_locked?: boolean; brightness?: number; contrast?: number; text_mode?: 'clean' | 'overlay'; standard_font_size?: number | null; mask_gap_ratio?: number | null };
export type LayerPatch = { locked?: boolean; visible?: boolean; move?: 'up' | 'down' };
export type Dialogue = { id: string; text: string; bubble_id: string | null; source_region_id: string | null; x: number; y: number; width: number; height: number; family: string; size: number; weight: number; minimum_size: number; color: string; alignment: 'left' | 'center' | 'right'; visible: boolean; auto_fit: boolean; padding: number; style?: DialogueStyle; locked?: boolean; manual_box?: boolean };
export type TypographyRender = { png: string; width: number; height: number; bleedX?: number; bleedY?: number; effectiveSize: number; resolvedFamily: string; resolvedWeight: number; resolvedItalic?: boolean; layoutWidth?: number; lines?: string[]; overflow: boolean; usedMask?: boolean; maskSource?: string; gapPx?: number; pixelCheckPassed?: boolean; usedHyphenation?: boolean; warnings: string[]; contentRect: number[]; durationMs: number; cacheHit: boolean; coverRect?: number[] | null; coverPng?: string; overlayOrigin?: [number, number] };
export type TypographyDebugItem = { id: string; bubbleId: string | null; rect: [number, number, number, number]; mode: 'mask' | 'manual_box'; maskSource: string; effectiveSize: number; gapPx: number; overflow: boolean; pixelCheckPassed: boolean; usedHyphenation?: boolean; opticalCenter: [number, number]; category: string; ratio: number | null };
export type TypographyDebugOverlay = { png: string; width: number; height: number; items: TypographyDebugItem[] };
export type QaOverflowIssue = { pageId: string; pageIndex: number; pageName: string; dialogueId: string; bubbleId: string | null; label: string; text: string; effectiveSize: number; requestedSize: number; maskSource: string; usedHyphenation: boolean; reason: string };
export type QaPageSummary = {
  pageId: string;
  pageIndex: number;
  pageName: string;
  revision: number;
  totalBubbles: number;
  translatedCount: number;
  untranslatedCount?: number;
  overflowCount: number;
  missingFontCount?: number;
  missingFonts?: string[];
  leftoverTextScanned?: boolean;
  leftoverTextCount?: number;
  leftoverTextRects?: [number, number, number, number][];
  approved?: boolean;
  issues: QaOverflowIssue[];
};
export type ChapterQaReport = {
  pages: QaPageSummary[];
  totalOverflow: number;
  totalUntranslated?: number;
  totalMissingFonts?: number;
  totalLeftoverText?: number;
  leftoverScannedPages?: number;
  approvedPages?: number;
  readyForRelease?: boolean;
  issues: QaOverflowIssue[];
};
export type DocumentState = { sourceName: string; projectName: string | null; pageId: string; width: number; height: number; revision: number; dirty: boolean; canUndo: boolean; canRedo: boolean; undoCount?: number; redoCount?: number; historyLimit?: number; savedPath: string | null; bubbles: Bubble[]; textRegions: TextRegion[]; dialogues: Dialogue[]; readingOrder: string[]; detectionRuns: Record<string, unknown>[]; composition?: PageComposition };
export type SaveReceipt = { path: string; sha256: string; bytes: number; revision: number; verified: boolean; savedPagesCount?: number; savedInCache?: boolean; state: State };
export type SystemCacheInfo = { recentImportsBytes: number; recentImportsCount: number; autosaveBytes: number; autosaveCount: number; totalBytes: number; cacheDir: string };
export type SystemCacheClearResult = { ok: boolean; freedBytes: number; removedEntries: number; recentImportsBytes: number; autosaveBytes: number; totalBytes: number };
export type AutosaveStatus = { available: boolean; projectName?: string; sourcePath?: string | null; activePageName?: string | null; totalPages?: number; savedPagesCount?: number; savedAtMs?: number };
export type AutosaveSnapshotResult = { ok: boolean; saved: boolean; savedPages?: number; savedAtMs?: number };
export type GlossaryTerm = { source: string; target: string; note: string };
export type SeriesGlossary = { id: string; name: string; keywords: string[]; pronounsNote: string; terms: GlossaryTerm[] };
export type GlossaryStore = { activeId: string | null; series: SeriesGlossary[] };
export type GlossaryResponse = GlossaryStore & { ok?: boolean; matchedSeriesId: string | null; activeChapterName: string | null };
export type ExportIssue = { dialogueId: string; dialogueLabel: string; bubbleId: string | null; candidateNumber: number | null; reason: string; code: string; requestedFamily: string; requestedWeight: number; requestedSize: number; resolvedFamily: string | null; resolvedWeight: number | null; resolvedSize: number | null };
export type ExportPreflight = { code: 'typesetting_preflight'; message: string; pageName: string; pageId: string; pageNumber: number; revision: number; issues: ExportIssue[] };
export type Job = {
  id: string;
  type: string;
  status: string;
  progress: number;
  cancelRequested: boolean;
  stage?: string;
  phase?: string;
  phaseLabel?: string;
  itemCurrent?: number;
  itemTotal?: number;
  itemUnit?: 'bubble' | 'region' | 'page' | string;
  pageCurrent?: number;
  pageTotal?: number;
  engineLabel?: string;
  startedAt?: number;
  editingAllowed?: boolean;
  currentPageId?: string;
  message?: string;
  error?: string;
  result?: Record<string, unknown>;
};
export type State = { schema: number; document: DocumentState | null; job: Job | null; chapter?: ChapterState | null; imagesChanged?: boolean; sourceChanged?: boolean };
export type Preview = { id: string; revision: number; maskPixels: number; analysis: Record<string, unknown>; bubbleId: string | null; textRegionId?: string | null };
export type ChapterPage = { id: string; name: string; width: number; height: number; revision: number; dirty: boolean; saved?: boolean; bubbles: number; cleaned?: boolean; translated?: boolean; approved?: boolean; thumbnail?: string };
export type PagePreviewMeta = { pageId: string; revision: number; width: number; height: number; bubbles: Bubble[]; textRegions: TextRegion[]; readingOrder: string[]; dialogues: Dialogue[]; workingDiffers: boolean };
export type ChapterState = { id: string; activePageId: string; dirty: boolean; savedPath: string | null; pages: ChapterPage[] };

export interface DeviceTelemetry {
  manufacturer: string;
  model: string;
  displayName: string;
}

export interface GpuTelemetry {
  name: string;
  shortName: string;
  driverVersion: string;
  cudaVersion: string;
  mode: string;
  vramTotalGb: number;
  vramUsedGb: number;
  vramPercent: number;
}

export interface RamTelemetry {
  totalGb: number;
  usedGb: number;
  percent: number;
}

export interface EngineTelemetry {
  backend: 'ready' | 'loading' | 'standby' | 'offline';
  yolo: 'ready' | 'loading' | 'standby' | 'offline';
  ogkalu: 'ready' | 'loading' | 'standby' | 'offline';
  majime?: 'ready' | 'loading' | 'standby' | 'offline';
  shimeji?: 'ready' | 'loading' | 'standby' | 'offline';
  inpainter: 'ready' | 'loading' | 'standby' | 'offline';
  onnxProvider?: string;
  executionProvider?: 'auto' | 'cpu';
}

export interface EnginePrefsInfo {
  executionProvider: 'auto' | 'cpu';
  directmlAvailable: boolean;
  activeProvider: string;
}

export interface SystemTelemetry {
  device: DeviceTelemetry;
  gpu: GpuTelemetry;
  ram: RamTelemetry;
  engines: EngineTelemetry;
}

type Session = { baseUrl: string; token: string };
export type FontEntry = { family: string; weights: number[]; italicWeights?: number[]; status?: 'Available' | 'Missing' | 'Fallback'; sample?: string; preview?: string | null; warning?: string; license?: string };
type FontCatalog = { fonts: FontEntry[] };

export function thumbDataUrl(raw?: string | null): string | null {
  if (!raw) return null;
  if (raw.startsWith('data:') || raw.startsWith('blob:') || raw.startsWith('http')) return raw;
  const mime = raw.startsWith('/9j/') ? 'image/jpeg' : 'image/png';
  return `data:${mime};base64,${raw}`;
}

export class ApiError extends Error {
  constructor(message: string, public readonly status?: number, public readonly preflight?: ExportPreflight) { super(message); }
  get reconnectable() { return this.status === undefined || this.status === 401; }
}

let connecting: Promise<Api> | null = null;

async function openSession(): Promise<Api> {
  let session: Session;
  if ('__TAURI_INTERNALS__' in window) {
    session = await invoke<Session>('bootstrap');
  } else {
    const baseUrl = import.meta.env.VITE_YUCHI_API as string | undefined;
    const token = import.meta.env.VITE_YUCHI_TOKEN as string | undefined;
    if (!baseUrl || !token) throw new Error('Jalankan melalui Start-Yuchi-Tauri.cmd agar backend lokal aktif.');
    session = { baseUrl, token };
  }
  const api = new Api(session);
  await api.get<State>('/v1/state');
  return api;
}

export function connect(): Promise<Api> {
  // StrictMode and Open can ask for the same startup concurrently.
  if (!connecting) connecting = (async () => {
    for (let attempt = 0; ; attempt++) {
      try { return await openSession(); }
      catch (error) {
        if (attempt >= 2 || (error instanceof ApiError && error.status !== undefined)) throw error;
        await new Promise(resolve => setTimeout(resolve, 300 * (attempt + 1)));
      }
    }
  })().finally(() => { connecting = null; });
  return connecting;
}

export class Api {
  private fonts: Promise<FontCatalog> | null = null;
  private fontGeneration = 0;
  private fontListeners = new Set<() => void>();
  constructor(private session: Session) {}

  // The catalog belongs to this API session, never to a document or selection.
  fontCatalog(): Promise<FontCatalog> {
    if (!this.fonts) {
      const generation = this.fontGeneration;
      this.fonts = this.get<FontCatalog>('/v1/typography/fonts').then(result => {
        return generation === this.fontGeneration ? result : this.fontCatalog();
      }, error => {
        if (generation !== this.fontGeneration) return this.fontCatalog();
        this.fonts = null;
        throw error;
      });
    }
    return this.fonts;
  }

  subscribeFontCatalog(listener: () => void): () => void {
    this.fontListeners.add(listener);
    return () => { this.fontListeners.delete(listener); };
  }

  // Also call this if a future font-source refresh changes the worker catalog.
  invalidateFontCatalog() {
    this.fontGeneration++;
    this.fonts = null;
    for (const listener of this.fontListeners) listener();
  }

  private timeoutFor(path: string, method: string): number {
    const clean = path.split('?')[0];
    if (
      clean === '/v1/open' ||
      clean === '/v1/open-path' ||
      clean === '/v1/pages/import' ||
      clean === '/v1/pages/export' ||
      clean === '/v1/page/resize' ||
      clean === '/v1/healing/roi' ||
      clean === '/v1/translation/test' ||
      clean === '/v1/translation/settings' ||
      clean === '/v1/translation/models' ||
      clean === '/v1/qa/scan-leftover' ||
      clean.startsWith('/v1/export/') ||
      clean.startsWith('/v1/save/')
    ) {
      return 300_000;
    }
    return method === 'POST' ? 60_000 : 30_000;
  }

  private async send(path: string, method = 'GET', body?: BodyInit, contentType?: string): Promise<Response> {
    const headers: Record<string, string> = { Authorization: `Bearer ${this.session.token}` };
    if (contentType) headers['Content-Type'] = contentType;
    const controller = new AbortController();
    const timeoutMs = this.timeoutFor(path, method);
    const timeout = setTimeout(() => controller.abort(), timeoutMs);
    let response: Response;
    try { response = await fetch(`${this.session.baseUrl}${path}`, { method, headers, body, signal: controller.signal }); }
    catch {
      if (controller.signal.aborted) {
        throw new ApiError(`Permintaan melewati batas waktu (${method} ${path.split('?')[0]}). Backend mungkin masih memproses operasi.`, 408);
      }
      if (path !== '/v1/typography/fonts') this.invalidateFontCatalog();
      throw new ApiError(`Koneksi backend gagal (${method} ${path.split('?')[0]}). Periksa koneksi/origin aplikasi lalu pilih Reconnect. Operasi belum dikonfirmasi; periksa keadaan proyek sebelum mencoba ulang.`);
    } finally { clearTimeout(timeout); }
    if (!response.ok) {
      if (response.status === 401 && path !== '/v1/typography/fonts') this.invalidateFontCatalog();
      let detail = `HTTP ${response.status}`;
      try {
        const value = (await response.json()).detail;
        if (value?.code === 'typesetting_preflight' && Array.isArray(value.issues)) throw new ApiError(value.message, response.status, value as ExportPreflight);
        if (typeof value === 'string') detail = value;
      } catch (error) { if (error instanceof ApiError) throw error; /* Response may not be JSON. */ }
      throw new ApiError(response.status === 401 ? 'Sesi backend ditolak (HTTP 401). Pilih Reconnect untuk memeriksa sesi aplikasi.' : detail, response.status);
    }
    return response;
  }

  async request<T>(path: string, method = 'GET', body?: BodyInit, contentType?: string): Promise<T> {
    const response = await this.send(path, method, body, contentType);
    return response.json() as Promise<T>;
  }

  get<T>(path: string) { return this.request<T>(path); }
  post<T>(path: string, value?: unknown) { return this.request<T>(path, 'POST', JSON.stringify(value ?? {}), 'application/json'); }

  save(kind: string) { return this.post<SaveReceipt>(`/v1/save/${kind}`); }

  async upload(file: File, discard = false): Promise<State> {
    const form = new FormData(); form.append('file', file);
    return this.request<State>(`/v1/open${discard ? '?discard=true' : ''}`, 'POST', form);
  }

  async uploadPages(files: File[], append = false, discard = false): Promise<State> {
    const form = new FormData(); files.forEach(file => form.append('files', file));
    return this.request<State>(`/v1/pages/import?append=${append}&discard=${discard}`, 'POST', form);
  }

  async image(kind: string): Promise<string> {
    const fmt = (kind === 'original' || kind === 'working') ? 'fmt=jpeg&' : '';
    const response = await this.send(`/v1/image/${kind}?${fmt}v=${Date.now()}`);
    return URL.createObjectURL(await response.blob());
  }

  async pageImage(pageId: string, kind: string): Promise<string> {
    const fmt = (kind === 'original' || kind === 'working') ? '?fmt=jpeg' : '';
    const response = await this.send(`/v1/pages/${pageId}/image/${kind}${fmt}`);
    return URL.createObjectURL(await response.blob());
  }

  async pagePreviewMeta(pageId: string): Promise<PagePreviewMeta> {
    return this.get<PagePreviewMeta>(`/v1/pages/${pageId}/preview-meta`);
  }

  async activatePage(pageId: string): Promise<State> {
    return this.post<State>(`/v1/pages/${pageId}/activate?defer_flush=1&omit_thumbnails=1`);
  }

  async downloadFromPath(path: string, fallbackFilename: string): Promise<void> {
    const response = await this.send(path);
    const header = response.headers.get('content-disposition') ?? '';
    const matched = /filename="?([^";]+)"?/.exec(header);
    const filename = matched?.[1] ?? fallbackFilename;
    const url = URL.createObjectURL(await response.blob());
    const anchor = document.createElement('a');
    anchor.href = url;
    anchor.download = filename;
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10_000);
  }

  async download(kind: string): Promise<void> {
    await this.downloadFromPath(
      `/v1/export/${kind}`,
      `yuchi.${kind === 'project' ? 'yui' : kind}`,
    );
  }

  async exportZip(kind: 'png' | 'jpeg' = 'png', range?: string): Promise<void> {
    const q = new URLSearchParams({ kind });
    if (range?.trim()) { q.set('scope', 'range'); q.set('range', range.trim()); }
    await this.downloadFromPath(`/v1/export/zip?${q.toString()}`, 'yuchi-pages.zip');
  }

  async exportCbz(kind: 'png' | 'jpeg' = 'png', scope: 'page' | 'chapter' = 'chapter', range?: string): Promise<void> {
    const q = new URLSearchParams({ kind, scope: range?.trim() ? 'range' : scope });
    if (range?.trim()) q.set('range', range.trim());
    await this.downloadFromPath(
      `/v1/export/cbz?${q.toString()}`,
      scope === 'chapter' || range?.trim() ? 'yuchi-chapter-export.cbz' : 'yuchi-page-export.cbz',
    );
  }

  async exportPdf(scope: 'page' | 'chapter' = 'chapter', range?: string): Promise<void> {
    const q = new URLSearchParams({ scope: range?.trim() ? 'range' : scope });
    if (range?.trim()) q.set('range', range.trim());
    await this.downloadFromPath(
      `/v1/export/pdf?${q.toString()}`,
      scope === 'chapter' || range?.trim() ? 'yuchi-chapter-export.pdf' : 'yuchi-page-export.pdf',
    );
  }

  async exportKrita(scope: 'page' | 'chapter' = 'page', range?: string): Promise<void> {
    const q = new URLSearchParams({ scope: range?.trim() ? 'range' : scope });
    if (range?.trim()) q.set('range', range.trim());
    await this.downloadFromPath(
      `/v1/export/krita?${q.toString()}`,
      scope === 'chapter' || range?.trim() ? 'yuchi-krita-ora.zip' : 'yuchi-krita.ora',
    );
  }

  async exportPsd(scope: 'page' | 'chapter' = 'page', range?: string): Promise<void> {
    const q = new URLSearchParams({ scope: range?.trim() ? 'range' : scope });
    if (range?.trim()) q.set('range', range.trim());
    await this.downloadFromPath(
      `/v1/export/psd?${q.toString()}`,
      scope === 'chapter' || range?.trim() ? 'yuchi-layered-psd.zip' : 'yuchi-layered.psd',
    );
  }

  async exportYuiPack(range?: string): Promise<void> {
    const q = new URLSearchParams();
    if (range?.trim()) q.set('range', range.trim());
    const qs = q.toString();
    await this.downloadFromPath(
      `/v1/export/yuipack${qs ? `?${qs}` : ''}`,
      'yuchivers-chapter.yuipack',
    );
  }

  async reorderPages(ids: string[]): Promise<State> {
    return this.post<State>('/v1/pages/reorder', { ids });
  }

  async deletePages(ids: string[]): Promise<State> {
    return this.post<State>('/v1/pages/delete-batch', { ids });
  }

  progress(onJob: (job: Job | null) => void, onDisconnect?: () => void): () => void {
    const url = this.session.baseUrl.replace(/^http/, 'ws') + '/v1/progress';
    let socket: WebSocket;
    let stopped = false;
    let attempts = 0;
    let timer: ReturnType<typeof setTimeout>;
    const open = () => {
      socket = new WebSocket(url, ['yuchi', this.session.token]);
      let previousMessage: string | undefined;
      socket.onmessage = event => {
        attempts = 0;
        if (event.data === previousMessage) return;
        let job: Job | null;
        try {
          job = JSON.parse(event.data) as Job | null;
        } catch {
          // Ignore malformed frame rather than crashing WS listener.
          return;
        }
        onJob(job);
        previousMessage = event.data;
      };
      socket.onclose = () => {
        if (stopped) return;
        this.invalidateFontCatalog();
        if (attempts++ < 3) timer = setTimeout(open, 500 * attempts);
        else onDisconnect?.();
      };
    };
    open();
    return () => { stopped = true; clearTimeout(timer); socket.close(); };
  }

  async openPath(path: string, discard = false): Promise<State> {
    return this.post<State>('/v1/open-path', { path, discard });
  }

  async openPaths(paths: string[], options?: { append?: boolean; discard?: boolean }): Promise<State> {
    return this.post<State>('/v1/open-path', {
      paths,
      append: Boolean(options?.append),
      discard: Boolean(options?.discard),
    });
  }

  async saveProjectManifest(folderPath: string, manifest: Record<string, any>): Promise<{ ok: boolean; path?: string }> {
    return this.post<{ ok: boolean; path?: string }>('/v1/chapter/save-manifest', { folderPath, manifest });
  }

  async getTelemetry(): Promise<SystemTelemetry> {
    return this.get<SystemTelemetry>('/v1/system/telemetry');
  }

  async validatePaths(paths: string[]): Promise<Record<string, boolean>> {
    const res = await this.post<{ results: Record<string, boolean> }>('/v1/system/validate_paths', { paths });
    return res.results;
  }

  async revealPath(path: string): Promise<boolean> {
    const res = await this.post<{ ok: boolean }>('/v1/system/reveal_path', { path });
    return res.ok;
  }

  async getSystemCache(): Promise<SystemCacheInfo> {
    return this.get<SystemCacheInfo>('/v1/system/cache');
  }

  async clearSystemCache(): Promise<SystemCacheClearResult> {
    return this.post<SystemCacheClearResult>('/v1/system/cache/clear');
  }

  async getEnginePrefs(): Promise<EnginePrefsInfo> {
    return this.get<EnginePrefsInfo>('/v1/system/engine-prefs');
  }

  async setEnginePrefs(executionProvider: 'auto' | 'cpu'): Promise<EnginePrefsInfo> {
    return this.post<EnginePrefsInfo>('/v1/system/engine-prefs', { executionProvider });
  }

  async getCoverThumb(path: string): Promise<{ coverImage: string | null; isVolumeCover: boolean }> {
    const res = await this.post<{ coverImage: string | null; isVolumeCover?: boolean }>('/v1/system/cover-thumb', { path });
    return {
      coverImage: res.coverImage ?? null,
      isVolumeCover: Boolean(res.isVolumeCover),
    };
  }

  async fetchPageImageUrl(
    pageId: string,
    kind: 'final' | 'working' | 'original' | 'mask',
    options?: { fmt?: 'jpeg' | 'png'; max?: number; revision?: number; signal?: AbortSignal },
  ): Promise<string> {
    const q = new URLSearchParams();
    if (options?.fmt) q.set('fmt', options.fmt);
    if (options?.max) q.set('max', String(options.max));
    if (options?.revision !== undefined) q.set('rev', String(options.revision));
    const qs = q.toString();
    const res = await fetch(`${this.session.baseUrl}/v1/pages/${encodeURIComponent(pageId)}/image/${kind}${qs ? `?${qs}` : ''}`, {
      headers: { Authorization: `Bearer ${this.session.token}` },
      signal: options?.signal,
    });
    if (!res.ok) throw new ApiError(`Gagal memuat halaman (${res.status})`, res.status);
    const blob = await res.blob();
    return URL.createObjectURL(blob);
  }

  async getAutosaveStatus(): Promise<AutosaveStatus> {
    return this.get<AutosaveStatus>('/v1/autosave/status');
  }

  async saveAutosaveSnapshot(): Promise<AutosaveSnapshotResult> {
    return this.post<AutosaveSnapshotResult>('/v1/autosave/snapshot');
  }

  async restoreAutosave(): Promise<State> {
    return this.post<State>('/v1/autosave/restore');
  }

  async clearAutosave(): Promise<{ ok: boolean }> {
    return this.post<{ ok: boolean }>('/v1/autosave/clear');
  }

  async getGlossaries(): Promise<GlossaryResponse> {
    return this.get<GlossaryResponse>('/v1/translation/glossaries');
  }

  async saveGlossaries(store: GlossaryStore): Promise<GlossaryResponse> {
    return this.post<GlossaryResponse>('/v1/translation/glossaries', store);
  }

  async scanQaLeftover(pageId?: string, force = false): Promise<ChapterQaReport> {
    return this.post<ChapterQaReport>('/v1/qa/scan-leftover', {
      ...(pageId ? { pageId } : {}),
      force,
    });
  }

  async setQaApproved(payload: {
    pageId?: string;
    approveAll?: boolean;
    approved: boolean;
  }): Promise<{ ok: boolean; report: ChapterQaReport; state: State }> {
    return this.post<{ ok: boolean; report: ChapterQaReport; state: State }>('/v1/qa/approve', payload);
  }
}

export async function fetchSystemTelemetry(api: Api | null): Promise<SystemTelemetry> {
  if (api) {
    try {
      return await api.getTelemetry();
    } catch {
      // fallback
    }
  }
  if ('__TAURI_INTERNALS__' in window) {
    try {
      return await invoke<SystemTelemetry>('get_system_telemetry');
    } catch {
      // fallback
    }
  }
  return {
    device: { manufacturer: 'PC Workstation', model: 'Desktop', displayName: 'Studio Workstation' },
    gpu: { name: 'DirectML / CPU Mode', shortName: 'GPU', driverVersion: 'N/A', cudaVersion: 'N/A', mode: 'CPU Mode', vramTotalGb: 0, vramUsedGb: 0, vramPercent: 0 },
    ram: { totalGb: 16.0, usedGb: 8.0, percent: 50 },
    engines: { backend: 'offline', yolo: 'standby', ogkalu: 'standby', inpainter: 'ready' }
  };
}

export async function pickExportDirectory(initialDir?: string, title?: string): Promise<string | null> {
  if ('__TAURI_INTERNALS__' in window) {
    try {
      const picked = await invoke<string | null>('pick_export_directory', {
        initialDir: initialDir || null,
        title: title || null,
      });
      return picked && picked.trim() ? picked.trim() : null;
    } catch {
      return null;
    }
  }
  return null;
}

export async function pickOpenFiles(options?: {
  multiple?: boolean;
  initialDir?: string;
  title?: string;
}): Promise<string[]> {
  if ('__TAURI_INTERNALS__' in window) {
    try {
      const picked = await invoke<string[]>('pick_open_files', {
        allowMultiple: options?.multiple ?? true,
        initialDir: options?.initialDir || null,
        title: options?.title || null,
      });
      return Array.isArray(picked) ? picked.map(p => p.trim()).filter(Boolean) : [];
    } catch {
      return [];
    }
  }
  return [];
}

export async function openExternalUrl(url: string): Promise<boolean> {
  if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
    try {
      return await invoke<boolean>('open_external_url', { url });
    } catch {
      return false;
    }
  }
  if (typeof window !== 'undefined' && typeof window.open === 'function') {
    return window.open(url, '_blank', 'noopener,noreferrer') !== null;
  }
  return false;
}
