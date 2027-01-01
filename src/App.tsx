import { sourceValue } from './ui/sourceText';
import { PageFrames, type PageFrame } from './ui/pageFrames';
import { PageNavigation } from './ui/pageNavigation';
import { processingPageIds, processingMessage, refreshJobImages, textCleanHint } from './ui/processing';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '@radix-ui/react-tooltip';
import { Toaster } from 'sonner';
import {
  AlertTriangle,
  ArrowRightLeft,
  Bandage,
  CircleHelp,
  Combine,
  Download,
  Eraser,
  Eye,
  FileText,
  FolderOpen,
  Languages,
  Lasso,
  Layers3,
  LayoutGrid,
  ListOrdered,
  MousePointer2,
  Paintbrush,
  PanelLeft,
  PanelRight,
  Plus,
  RotateCcw,
  Save,
  Scan,
  Settings,
  Sparkles,
  SplitSquareHorizontal,
  Trash2,
  Type,
  Upload,
  Wand2,
  X,
} from 'lucide-react';
import { MangaCleanLogo } from './components/YuchiCleanIcons';
import { Api, ApiError, type AutosaveStatus, type ChapterQaReport, type ChapterState, type DetectionMode, type Dialogue, type ExportPreflight, type Job, type PageComposition, type Preview, type QaOverflowIssue, type State, type TextRegion, type TypographyDebugOverlay, connect, pickExportDirectory, pickOpenFiles, thumbDataUrl } from './api';
import { ChapterNavigator, type PageRailStat } from './components/ChapterNavigator';
import { AtelierHomeScreen } from './components/AtelierHomeScreen';
import { addOrUpdateRecentProject, createThumbnailDataUrl, getProjectOpenTargets, loadRecentProjects, normalizePath, updateProjectInfo } from './utils/recentProjectsStorage';
import { extractDroppedFiles, isExternalFileDrag, naturalSortFiles } from './utils/fileDrop';
import { loadAtelierSettings, saveAtelierSettings } from './utils/settingsStorage';
import { ContextToolbar, DockResizeHandle, EngineStatusBar, FeatureBadge, InspectorDock, PageNavigator, StudioHeader, ToolRail, type WorkspaceStage } from './components/StudioShell';
import { PreferencesDialog, QuickExportDialog, type ExportBatchFormat, type SettingsSectionId, type TranslationSettings } from './components/PreferencesDialog';
import { GlossaryDialog } from './components/GlossaryDialog';
import { type HealingToolMode } from './components/HealingPanel';
import { CleanInspector, type CleanAccordion } from './components/CleanInspector';
import { PageLayersStack } from './components/PageLayersStack';
import { TranslateInspector } from './components/TranslateInspector';
import { ManualBridgeModal, ManualBridgeToast, type ManualBridgeApplyReceipt } from './components/ManualBridgeModal';
import { OnCanvasHud } from './components/OnCanvasHud';
import { LiveProgressDock } from './components/LiveProgressDock';
import { QALightbox } from './components/QALightbox';
import { CommandPalette, type PaletteCommand } from './components/CommandPalette';
import { blocksStudioShortcuts, resolveStudioShortcut } from './ui/shortcuts';
import { CanvasStatusControls, CanvasWorkspace, CanvasZoomStrip, ViewportModeControls, type CanvasTool, type HealingStroke, type PcdStage } from './components/CanvasWorkspace';
import { SourceTextDialog, sessionForRegion, type TextEditSession } from './components/SourceTextDialog';
import { RegionInteraction, type RegionRect } from './ui/regionEditing';
import { evaluateDialogueOverflow } from './ui/mangaUtils';
import { QolCanvasContext } from './ui/qolContext';
import { TypographySession } from './ui/typography';
import { TYPOGRAPHY_PRESETS, TypographyControls, TypographyExportNotice, TypographyLayerList } from './components/Typography';
import { ViewportController, type Point } from './ui/viewport';

type Tool = CanvasTool;
type Density = 'Balanced' | 'Compact' | 'Comfortable';
const emptySelection = new Set<string>();

function mergeChapterThumbnails(previous: ChapterState | null | undefined, next: State): State {
  if (!next.chapter || !previous || next.chapter.id !== previous.id) return next;
  const prevById = new Map(previous.pages.map(p => [p.id, p]));
  let changed = false;
  const pages = next.chapter.pages.map(p => {
    const prev = prevById.get(p.id);
    if (!prev) return p;
    const thumbnail = p.thumbnail || prev.thumbnail;
    // Reuse identical previous row reference so memoized ChapterPageRow skips untouched sidebar thumbnails
    if (
      prev.name === p.name &&
      prev.width === p.width &&
      prev.height === p.height &&
      prev.revision === p.revision &&
      prev.dirty === p.dirty &&
      prev.saved === p.saved &&
      prev.bubbles === p.bubbles &&
      prev.cleaned === p.cleaned &&
      prev.translated === p.translated &&
      prev.thumbnail === thumbnail
    ) {
      changed = true;
      return prev;
    }
    if (!p.thumbnail && thumbnail) {
      changed = true;
      return { ...p, thumbnail };
    }
    return p;
  });
  return changed ? { ...next, chapter: { ...next.chapter, pages } } : next;
}

function defaultSpeechLettering(width: number, height: number, pageWidth: number, pageHeight: number) {
  const preferred = Math.max(18, Math.min(64, Math.round(Math.min(pageWidth, pageHeight) * 0.026)));
  const padding = Math.max(1, Math.min(3, Math.round(Math.min(width, height) * 0.02)));
  return {
    family: 'Komika Text Kaps',
    weight: 700,
    size: preferred,
    minimum_size: 8,
    color: '#111216',
    alignment: 'center' as const,
    auto_fit: true,
    padding,
    style: { italic: false, line_height: 0.94, letter_spacing: -0.2 },
  };
}
function useImage(url: string | null): HTMLImageElement | null {
  const [image, setImage] = useState<HTMLImageElement | null>(null);
  useEffect(() => {
    if (!url) { setImage(null); return; }
    let cancelled = false;
    const next = new Image();
    next.onload = () => { if (!cancelled) setImage(next); };
    next.src = url;
    return () => { cancelled = true; next.onload = null; if (url.startsWith('blob:')) URL.revokeObjectURL(url); };
  }, [url]);
  return image;
}

function IconButton({ label, disabled, onClick, children, active = false }: { label: string; disabled?: boolean; onClick: () => void; children: React.ReactNode; active?: boolean }) {
  return <Tooltip><TooltipTrigger asChild><button type="button" className={`icon-button ${active ? 'active' : ''}`} aria-label={label} disabled={disabled} onClick={onClick}>{children}</button></TooltipTrigger><TooltipContent className="tooltip" sideOffset={7}>{label}</TooltipContent></Tooltip>;
}

function WorkspaceStatusBar({
  controller,
  connected,
  document,
  job,
  selected,
  tool,
  activeContext,
  chapterChip,
  centerControls,
  rightControls,
  errorCount,
  onJumpError,
  onCancel,
}: {
  controller: ViewportController;
  connected: boolean;
  document: State['document'];
  job: Job | null;
  selected: number;
  tool: Tool;
  activeContext: string;
  chapterChip?: { variant: 'ok' | 'warn' | 'err'; label: string; title?: string; onClick?: () => void } | null;
  centerControls?: ReactNode;
  rightControls?: ReactNode;
  errorCount: number;
  onJumpError?: () => void;
  onCancel?: () => void;
}) {
  const { scale } = useSyncExternalStore(controller.subscribeMetrics, controller.getMetrics, controller.getMetrics);
  return (
    <EngineStatusBar
      connected={connected}
      document={document}
      job={job}
      selected={selected}
      tool={tool}
      controller={controller}
      activeContext={activeContext}
      chapterChip={chapterChip}
      centerControls={centerControls}
      rightControls={rightControls}
      zoomPercent={document ? Math.round(scale * 100) : undefined}
      errorCount={errorCount}
      onJumpError={onJumpError}
      onCancel={onCancel}
    />
  );
}

export default function App() {
  const [api, setApi] = useState<Api | null>(null);
  const [state, setState] = useState<State>({ schema: 1, document: null, job: null });
  const [error, setError] = useState('');
  const [exportIssues, setExportIssues] = useState<ExportPreflight | null>(null);
  const [saveNotice, setSaveNotice] = useState('');
  const [busy, setBusy] = useState(false);
  const [operation, setOperation] = useState<string | null>(null);
  const [operationProgress, setOperationProgress] = useState<number | undefined>(undefined);
  const initialAtelierSettings = useMemo(() => loadAtelierSettings(), []);
  const [leftCollapsed, setLeftCollapsed] = useState(false);
  const [rightCollapsed, setRightCollapsed] = useState(false);
  const [leftWidth, setLeftWidth] = useState(172);
  const [rightWidth, setRightWidth] = useState(274);
  const [exportOpen, setExportOpen] = useState(false);
  const [showOriginal] = useState(true);
  const [showWorking, setShowWorking] = useState(true);
  const [showRegions] = useState(true);
  const [showSelection, setShowSelection] = useState(true);
  const [regionGesture, setRegionGesture] = useState(false);
  const [textEditor, setTextEditor] = useState<TextEditSession | null>(null);
  const [textEditorError, setTextEditorError] = useState('');
  const interaction = useMemo(() => new RegionInteraction(), []);
  const typography = useMemo(() => new TypographySession(), []);
  const typographyLive = useSyncExternalStore(typography.subscribe, typography.getSnapshot, typography.getSnapshot);
  const [typographyDirty, setTypographyDirty] = useState(false);
  const [activeLayer, setActiveLayer] = useState<'bubble' | 'source' | 'dialogue' | null>(null);
  const [selectedDialogueId, setSelectedDialogueId] = useState<string | null>(null);
  const [approvedMap, setApprovedMap] = useState<Record<string, Set<string>>>({});
  const [showTypography, setShowTypography] = useState(true);
  const [density, setDensity] = useState<Density>(() => (localStorage.getItem('yuchi-tauri-density') as Density) || 'Balanced');
  const [settings, setSettings] = useState<null | { section: SettingsSectionId; needsGeminiKey?: boolean; fromSidebar?: 'fonts' | 'engine' }>(null);
  const [exportFormat, setExportFormat] = useState<'png' | 'jpeg'>('png');
  const [tool, setTool] = useState<Tool>('select');
  const viewport = useMemo(() => new ViewportController(), []);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [selectedTextIds, setSelectedTextIds] = useState<Set<string>>(new Set());
  const [reorderMode, setReorderMode] = useState(false);
  const [reorderQueue, setReorderQueue] = useState<string[]>([]);
  const [expandBusy, setExpandBusy] = useState(false);
  const qolActionsRef = useRef({
    reorderMode: false,
    canMerge: false,
    canSplit: false,
    toggleReorderMode: async () => {},
    finishReorderMode: async () => {},
    mergeSelectedBoxes: async () => {},
    splitSelectedBox: async () => {},
  });
  const [showBoxes, setShowBoxes] = useState(true);
  const [showRulers, setShowRulers] = useState(false);
  const [showMask, setShowMask] = useState(false);
  const frames = useMemo(() => new PageFrames(undefined, undefined, 200_000_000, 30), []);
  const navigation = useMemo(() => new PageNavigation(), []);
  const [pageFrame, setPageFrame] = useState<PageFrame | null>(null);
  const [pendingPageId, setPendingPageId] = useState<string | null>(null);
  const [activeView, setActiveView] = useState<'home' | 'workspace'>('home');
  const [activeProjectId, setActiveProjectId] = useState<string | null>(null);
  const bindingProjectIdRef = useRef<string | null>(null);
  const originalUrl = pageFrame?.originalUrl ?? null;

  const [brushRadius, setBrushRadius] = useState(20);
  const [healingStrokes, setHealingStrokes] = useState<HealingStroke[]>([]);
  const [healBrushMode, setHealBrushMode] = useState<'add' | 'erase'>('add');
  const [healEngineMode, setHealEngineMode] = useState<'auto' | 'local' | 'ai'>('auto');
  const [maskUrl, setMaskUrl] = useState<string | null>(null);
  const [pcdStage, setPcdStage] = useState<PcdStage>('cleaned');
  const [preview, setPreview] = useState<Preview | null>(null);
  const [layerOpacity, setLayerOpacity] = useState({ typeset: 100, mask: 60, working: 100, original: 100 });
  const [, setHealingMode] = useState<HealingToolMode>('ai-brush');
  const [inpaintEngine, setInpaintEngine] = useState<'lama' | 'opencv'>(() => initialAtelierSettings.inpainting.defaultEngine);
  const [healingDilation, setHealingDilation] = useState(() => initialAtelierSettings.inpainting.autoDilation ?? 2);
  const [autoWhiteHalo, setAutoWhiteHalo] = useState(() => initialAtelierSettings.inpainting.autoWhiteHalo ?? true);
  const [healingContextPadding] = useState(64);
  const [autoHealOnRelease, setAutoHealOnRelease] = useState(false);
  const [pureColor, setPureColor] = useState<[number, number, number]>([255, 255, 255]);
  const [eyedropperActive, setEyedropperActive] = useState(false);
  const [method, setMethod] = useState(() => initialAtelierSettings.inpainting.defaultEngine === 'opencv' ? 'Telea Inpainting' : 'Auto / Recommended');
  const [provider, setProvider] = useState<string>(() => initialAtelierSettings.bubbleOcr.detectionModel || 'majime_v2');
  const [detectionMode, setDetectionMode] = useState<DetectionMode>(() => initialAtelierSettings.bubbleOcr.detectionModel === 'ogkalu' || localStorage.getItem('yuchi-tauri-detection-mode') === 'text' ? 'text' : 'bubble');
  const [includeFreeText, setIncludeFreeText] = useState<boolean>(() => localStorage.getItem('yuchi-tauri-include-free-text') !== 'false');
  const [onlyEmptyOrChanged, setOnlyEmptyOrChanged] = useState<boolean>(() => {
    try {
      const saved = localStorage.getItem('yuchi-translate-only-empty');
      return saved === null ? true : saved === 'true';
    } catch {
      return true;
    }
  });
  const [autosaveStatus, setAutosaveStatus] = useState<AutosaveStatus | null>(null);
  const [autoSaveIntervalSec, setAutoSaveIntervalSec] = useState<number>(() => initialAtelierSettings.appearance.autoSaveIntervalSec ?? 180);
  const [manualRect, setManualRect] = useState<[number, number, number, number] | null>(null);
  const [text, setText] = useState('');
  const [activeTextId, setActiveTextId] = useState<string | null>(null);
  const [newDialogue, setNewDialogue] = useState('');
  const [queuedPages, setQueuedPages] = useState<Set<string>>(new Set());
  const [detectAll, setDetectAll] = useState(false);
  const [resizeWidth, setResizeWidth] = useState('');
  const [resizeHeight, setResizeHeight] = useState('');
  const [lockAspect, setLockAspect] = useState(true);
  const [navigatorExpanded, setNavigatorExpanded] = useState(false);
  const appendImport = useRef(false);
  const folderInput = useRef<HTMLInputElement>(null);
  const sourceFocused = useRef(false);
  const sourceCommit = useRef<Promise<void>>(Promise.resolve());
  const progressVersion = useRef('');
  const [manualDraft, setManualDraft] = useState('');
  const workspaceDragDepthRef = useRef(0);
  const [workspaceDropZone, setWorkspaceDropZone] = useState<'canvas' | 'pagestrip' | null>(null);
  const [stage, setStage] = useState<WorkspaceStage>('clean');
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [brushHardness, setBrushHardness] = useState(85);
  const [zenCollapse, setZenCollapse] = useState(false);
  const [isPaintingStroke, setIsPaintingStroke] = useState(false);
  const [cleanAccordion, setCleanAccordion] = useState<CleanAccordion>(null);
  const [typesetAdvancedOpen, setTypesetAdvancedOpen] = useState(false);
  const [activePresetSlot, setActivePresetSlot] = useState<number | null>(1);
  const [protectBubbleBorder, setProtectBubbleBorder] = useState(true);
  const [manualBridgeOpen, setManualBridgeOpen] = useState(false);
  const [glossaryOpen, setGlossaryOpen] = useState(false);
  const [manualBridgeToast, setManualBridgeToast] = useState<{ batchId: string; appliedCount: number; skippedExistingCount: number } | null>(null);
  const [showDebugOverlay, setShowDebugOverlay] = useState(false);
  const [debugOverlay, setDebugOverlay] = useState<TypographyDebugOverlay | null>(null);
  const [qaReport, setQaReport] = useState<ChapterQaReport | null>(null);
  const pendingQaJumpRef = useRef<{ pageId: string; dialogueId: string } | null>(null);

  const fileInput = useRef<HTMLInputElement>(null);
  const completedJob = useRef<string | null>(null);
  const heldTool = useRef<Tool | null>(null);
  const original = pageFrame && pageFrame.pageId === state.document?.pageId ? pageFrame.original : null;
  const working = pageFrame && pageFrame.pageId === state.document?.pageId ? pageFrame.working : null;
  const containers = null;
  const mask = useImage(maskUrl);
  const document = state.document;
  const documentFrameKey = document && state.chapter ? `${state.chapter.id}:${document.revision}` : undefined;
  const lastDocumentFrameKey = useRef<string | undefined>(undefined);
  const pendingPage = state.chapter?.pages.find(page => page.id === pendingPageId && page.id !== document?.pageId);
  const fullCached = pendingPage && state.chapter ? frames.peek(pendingPage.id, `${state.chapter.id}:${pendingPage.revision}`) : null;
  // Never stretch the low-res sidebar thumbnail onto the full canvas; show only full-resolution cached frames.
  const cachedPreview = fullCached;
  const composition = document?.composition ?? {};
  const active = useMemo(() => document?.bubbles.find(bubble => selected.has(bubble.id)) ?? null, [document, selected]);
  const activeText = useMemo(() => document?.textRegions.find(region => region.id === activeTextId) ?? null, [document, activeTextId]);
  const sourceDirty = activeText ? manualDraft !== (sourceValue(activeText)) : Boolean(text);
  const displayDocument = document && (sourceDirty || Boolean(newDialogue && !selectedDialogueId) || regionGesture || textEditor || typographyDirty || state.chapter?.dirty) ? { ...document, dirty: true } : document;
  const linkedDialogues = active ? document?.dialogues.filter(layer => layer.bubble_id === active.id) ?? [] : [];
  const activeDialogue = document?.dialogues?.find(text => text.id === selectedDialogueId)
    ?? (activeLayer === 'source' && activeText
      ? document?.dialogues.find(text => text.source_region_id === activeText.id) ?? null
      : linkedDialogues[0] ?? null);
  const jobActive = state.job?.status === 'queued' || state.job?.status === 'running';
  const running = jobActive && !state.job?.editingAllowed;
  const scanBusy = Boolean((jobActive && ['process', 'detect-bubbles', 'detect-text'].includes(state.job?.type ?? '')) || (busy && operation?.startsWith('Detecting')));
  const translateBusy = Boolean((jobActive && state.job?.type === 'translate') || (busy && operation === 'Preparing translation…'));

  useEffect(() => {
    if (pcdStage !== 'mask' || !api || !document) return;
    let cancelled = false;
    void api.image('mask')
      .then(url => {
        if (cancelled) { URL.revokeObjectURL(url); return; }
        setMaskUrl(url);
      })
      .catch(() => {});
    return () => { cancelled = true; };
  }, [pcdStage, api, document?.pageId, document?.revision]);

  const reportError = useCallback((reason: unknown) => {
    setError(reason instanceof Error ? reason.message : String(reason));
    setExportIssues(reason instanceof ApiError ? reason.preflight ?? null : null);
    if (reason instanceof ApiError && reason.reconnectable) setApi(null);
  }, []);

  useEffect(() => { typography.configure(api, document, { state: setState, dirty: setTypographyDirty, error: reportError }); if (selectedDialogueId && !document?.dialogues?.some(text => text.id === selectedDialogueId)) setSelectedDialogueId(null); }, [api, document, typography, reportError, selectedDialogueId]);
  useEffect(() => () => typography.dispose(), [typography]);

  useEffect(() => { if(!sourceFocused.current)setManualDraft(sourceValue(activeText)); }, [activeText?.id, activeText?.text, activeText?.sourceEdited, activeText?.ocr?.edited_text]);


  useEffect(() => () => frames.dispose(), [frames]);
  const lamaWarmedRef = useRef(false);
  const chapterRef = useRef<ChapterState | null>(null);
  chapterRef.current = state.chapter ?? null;

  // Preload nearby chapter pages with concurrency=2 (instant JPEG cache on Rust backend)
  // including lightweight region metadata so switching to any nearby page paints full boxes on Frame 0.
  const preloadSignature = state.chapter
    ? `${state.chapter.id}|${state.chapter.activePageId}|${state.chapter.pages.map(p => `${p.id}:${p.revision}:${p.cleaned ? 1 : 0}`).join(',')}`
    : '';
  useEffect(() => {
    if (!api || !preloadSignature || jobActive) return;
    let cancelled = false;
    const preloadPages = async () => {
      const chapter = chapterRef.current;
      if (!chapter) return;
      const pages = chapter.pages;
      const activeIdx = pages.findIndex(p => p.id === chapter.activePageId);
      if (activeIdx < 0) return;
      const targets: typeof pages = [];
      for (let dist = 1; dist < pages.length && targets.length < 24; dist++) {
        if (activeIdx + dist < pages.length) targets.push(pages[activeIdx + dist]);
        if (activeIdx - dist >= 0 && targets.length < 24) targets.push(pages[activeIdx - dist]);
      }
      let cursor = 0;
      const worker = async () => {
        while (!cancelled) {
          const page = targets[cursor++];
          if (!page) break;
          const key = `${chapter.id}:${page.revision}`;
          if (frames.peek(page.id, key)) continue;
          const skipWorking = !page.cleaned && page.revision === 0;
          await frames.preload(api, page.id, key, { skipWorking }).catch(() => false);
        }
      };
      await Promise.all([worker(), worker()]);
    };
    const timer = setTimeout(preloadPages, 16);
    return () => { cancelled = true; clearTimeout(timer); };
  }, [api, preloadSignature, jobActive, frames]);
  const preloadPageById = useCallback((pageId: string) => {
    const chapter = chapterRef.current;
    if (!api || !chapter || jobActive) return;
    const page = chapter.pages.find(p => p.id === pageId);
    if (!page) return;
    const key = `${chapter.id}:${page.revision}`;
    if (frames.peek(page.id, key)) return;
    const skipWorking = !page.cleaned && page.revision === 0;
    void frames.preload(api, page.id, key, { skipWorking }).catch(() => false);
  }, [api, jobActive, frames]);
  useLayoutEffect(() => {
    lastDocumentFrameKey.current = documentFrameKey;
    if (document && documentFrameKey) {
      frames.rememberDetections(
        document.pageId,
        documentFrameKey,
        document.bubbles.filter(b => !b.excluded),
        document.textRegions,
        documentFrameKey,
        document.readingOrder,
        document.dialogues,
      );
    }
  }, [document, documentFrameKey, frames, pageFrame]);
  const refresh = useCallback(async (client: Api, withImages = false, knownState?: State, ready?: () => void, workingOnly = false, reuseFrame = false, textScanOnly = false) => {
    if (navigation.running && !knownState) return;
    const version = frames.version;
    const previousKey = lastDocumentFrameKey.current;
    const rawNext = knownState ?? await client.get<State>('/v1/state');
    const next = mergeChapterThumbnails(chapterRef.current, rawNext);
    if (version !== frames.version || (navigation.running && !knownState)) return;
    if (withImages && next.document) {
      const publish = (frame: PageFrame) => { setPageFrame(frame); setState(next); ready?.(); };
      const cacheKey = next.chapter ? `${next.chapter.id}:${next.document.revision}` : undefined;
      const rowMeta = next.chapter?.pages.find(p => p.id === next.document?.pageId);
      const skipWorking = Boolean(rowMeta && !rowMeta.cleaned && rowMeta.revision === 0 && !next.document.dirty);
      if (workingOnly) await frames.loadWorking(client, next.document.pageId, publish, cacheKey);
      else await frames.load(client, next.document.pageId, publish, cacheKey, reuseFrame, { skipWorking });
    } else if (withImages) {
      frames.dispose(); setPageFrame(null); setState(next);
      setMaskUrl(previous => { if (previous) URL.revokeObjectURL(previous); return null; });
      setPreview(null); setSelected(new Set()); setActiveTextId(null); setManualRect(null);
      ready?.();
    } else {
      if (textScanOnly && next.document && next.chapter && previousKey) {
        frames.rememberTextRegions(next.document.pageId, `${next.chapter.id}:${next.document.revision}`, next.document.textRegions, previousKey);
      }
      setState(next);
    }
  }, [frames, navigation]);

  useEffect(() => {
    let closed = false;
    connect().then(async client => { if (!closed) { await refresh(client, true); if (!closed) setApi(client); } }).catch(reason => { if (!closed) reportError(reason); });
    return () => { closed = true; };
  }, [refresh, reportError]);

  useEffect(() => {
    if (!api) return;
    return api.progress(job => {
      setState(previous => ({ ...previous, job }));
      const version = `${job?.id}:${job?.result?.stateVersion}`;
      if (job?.editingAllowed && job.result?.stateVersion && version !== progressVersion.current) {
        progressVersion.current = version;
        void api.get<State>('/v1/state').then(next => setState(previous => next.document && previous.document && next.document.pageId === previous.document.pageId && next.document.revision >= previous.document.revision ? { ...next, job: previous.job } : previous)).catch(reportError);
      }
      if (job && (job.status === 'done' || job.status === 'failed' || job.status === 'cancelled') && completedJob.current !== `${job.id}:${job.status}`) {
        completedJob.current = `${job.id}:${job.status}`;
        void refresh(api, refreshJobImages(job), undefined, undefined, job.type === 'detect-text', false, false)
          .catch(reportError);
        if(job.status==='done' && ['process','detect-bubbles','detect-text'].includes(job.type))setSaveNotice(processingMessage(job));
        if(job.status==='done' && job.type==='translate') {
          const count = Number(job.result?.translatedRegions ?? 0);
          const unreadable = Number(job.result?.unreadableRegions ?? 0);
          setSaveNotice(count || unreadable ? `${count} dialogue region(s) translated${unreadable ? ` · ${unreadable} crops unreadable or without dialogue` : ''}.` : 'No new dialogue to translate. Detect regions first if the page is empty.');
        }
        if (job.status === 'done' && Array.isArray(job.result?.failures) && job.result.failures.length) setError(`${job.result.failures.length} processing item(s) failed. Completed results were retained.`);
        if (job.status === 'failed') setError(job.error ?? 'Pekerjaan gagal.');
      }
    }, () => { setApi(null); setError('Koneksi progress backend terputus. Pilih Reconnect untuk memeriksa sesi dan keadaan proyek.'); });
  }, [api, refresh, reportError]);

  useEffect(() => { localStorage.setItem('yuchi-tauri-density', density); }, [density]);
  useEffect(() => { localStorage.setItem('yuchi-tauri-detection-mode', detectionMode); }, [detectionMode]);
  useEffect(() => { localStorage.setItem('yuchi-tauri-include-free-text', String(includeFreeText)); }, [includeFreeText]);
  useEffect(() => {
    setHealingStrokes([]);
    if (document) {
      setResizeWidth(String(document.width));
      setResizeHeight(String(document.height));
    } else {
      setResizeWidth('');
      setResizeHeight('');
    }
  }, [document?.pageId, document?.width, document?.height]);
  useEffect(() => {
    const onBeforeUnload = (event: BeforeUnloadEvent) => {
      if (displayDocument?.dirty) {
        event.preventDefault();
        event.returnValue = '';
      }
    };
    window.addEventListener('beforeunload', onBeforeUnload);
    return () => window.removeEventListener('beforeunload', onBeforeUnload);
  }, [displayDocument?.dirty]);
  useEffect(() => {
    const syncNarrowViewport = () => {
      if (typeof window === 'undefined') return;
      if (window.innerWidth < 1280 && viewport.getSnapshot().mode === 'dual') {
        viewport.update({ mode: stage === 'clean' ? 'onion' : 'single', peek: false });
      }
    };
    window.addEventListener('resize', syncNarrowViewport);
    return () => window.removeEventListener('resize', syncNarrowViewport);
  }, [viewport, stage]);

  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      const inWorkspace = activeView === 'workspace';
      if ((event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === 'k') {
        if (settings || exportOpen || textEditor) return;
        event.preventDefault();
        setPaletteOpen(prev => !prev);
        return;
      }
      if (paletteOpen) return;
      if (event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey && inWorkspace && document && !blocksStudioShortcuts(event.target, event.isComposing)) {
        const digit = Number(event.key);
        if (digit >= 1 && digit <= 5) {
          event.preventDefault();
          applyTypographyPreset(digit as 1 | 2 | 3 | 4 | 5);
          return;
        }
      }
      if (event.key === 'Tab' && inWorkspace && !blocksStudioShortcuts(event.target, event.isComposing) && document && !settings && !exportOpen && !textEditor && !busy && !running) {
        event.preventDefault();
        cycleBubble(event.shiftKey ? -1 : 1);
        return;
      }
      if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && inWorkspace && document && !settings && !exportOpen && !textEditor && !busy && !running) {
        event.preventDefault();
        approveAndAdvance();
        return;
      }
      if (event.key === '\\' && inWorkspace && !blocksStudioShortcuts(event.target, event.isComposing) && document) {
        event.preventDefault();
        viewport.cycleMode();
        return;
      }
      if (event.key === 'PageDown' && inWorkspace && !blocksStudioShortcuts(event.target, event.isComposing) && canNavigate) {
        const next = goToAdjacentPage(1);
        if (next) { event.preventDefault(); next(); }
        return;
      }
      if (event.key === 'PageUp' && inWorkspace && !blocksStudioShortcuts(event.target, event.isComposing) && canNavigate) {
        const prev = goToAdjacentPage(-1);
        if (prev) { event.preventDefault(); prev(); }
        return;
      }
      if (event.key === 'Escape') {
        const activeEl = window.document.activeElement;
        if (activeEl instanceof HTMLTextAreaElement || activeEl instanceof HTMLInputElement) {
          activeEl.blur();
          return;
        }
        if (cleanAccordion) {
          event.preventDefault();
          setCleanAccordion(null);
          return;
        }
        if (typesetAdvancedOpen) {
          event.preventDefault();
          setTypesetAdvancedOpen(false);
          return;
        }
      }
      if((event.key === 'Delete' || event.key === 'Backspace') && inWorkspace && !blocksStudioShortcuts(event.target, event.isComposing) && !settings && !exportOpen && !textEditor && !busy && !running) {
        if (selectedDialogueId) {
          event.preventDefault();
          deleteDialogue(selectedDialogueId);
        } else if (activeTextId) {
          event.preventDefault();
          deleteTextRegion(activeTextId);
        } else if (active) {
          event.preventDefault();
          deleteActiveBubble();
        }
        return;
      }
      if (!blocksStudioShortcuts(event.target, event.isComposing) && inWorkspace && (event.key === 'Escape' || event.key === 'Enter') && !settings && !exportOpen && !textEditor && !regionGesture && qolActionsRef.current.reorderMode) {
        event.preventDefault();
        event.stopPropagation();
        void qolActionsRef.current.finishReorderMode();
        return;
      }
      if (event.key === 'Escape' && !settings && !exportOpen && !textEditor && !regionGesture) {
        if (eyedropperActive) {
          event.preventDefault();
          setEyedropperActive(false);
          return;
        }
        if (preview && !busy && !running) {
          event.preventDefault();
          setPreview(null);
          setMaskUrl(null);
          setShowMask(false);
          return;
        }
        if (activeView === 'home' && document) {
          event.preventDefault();
          setActiveView('workspace');
          return;
        }
      }
      if ((event.ctrlKey || event.metaKey) && event.shiftKey && event.key.toLowerCase() === 'o') {
        if (busy || running || jobActive || settings || exportOpen || manualBridgeOpen || textEditor || blocksStudioShortcuts(event.target, event.isComposing)) return;
        event.preventDefault();
        chooseFolder();
        return;
      }
      if (!inWorkspace && event.key === 'Enter' && !event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey) {
        if (!busy && !running && !settings && !exportOpen && !manualBridgeOpen && !paletteOpen && !textEditor && (document || state.chapter) && !blocksStudioShortcuts(event.target, event.isComposing)) {
          const targetEl = event.target as HTMLElement | null;
          if (!targetEl?.closest('button, a, [role="button"], [role="menuitem"]')) {
            event.preventDefault();
            setActiveView('workspace');
            return;
          }
        }
      }
      if ((event.ctrlKey || event.metaKey) && !event.shiftKey && event.key.toLowerCase() === 'n') {
        if (busy || running || jobActive || settings || exportOpen || textEditor || blocksStudioShortcuts(event.target, event.isComposing)) return;
        event.preventDefault();
        chooseFolder();
        return;
      }
      if (inWorkspace && !blocksStudioShortcuts(event.target, event.isComposing) && !settings && !exportOpen && !textEditor && !regionGesture && document) {
        if (event.key === '[' || event.key === ']') {
          event.preventDefault();
          const delta = event.key === '[' ? -4 : 4;
          setBrushRadius(prev => Math.max(1, Math.min(120, prev + delta)));
          return;
        }
        if (event.key === 'Enter' && preview && !busy && !running) {
          event.preventDefault();
          clean();
          return;
        }
      }
      const shortcut = resolveStudioShortcut(event);
      if (!shortcut) return;
      if (event.ctrlKey || event.metaKey) event.preventDefault();
      if (blocksStudioShortcuts(event.target, event.isComposing) || settings || exportOpen || manualBridgeOpen || textEditor || regionGesture || event.repeat) return;
      if (!inWorkspace && shortcut !== 'open' && shortcut !== 'settings' && shortcut !== 'command-palette') return;
      event.preventDefault();
      if (shortcut === 'command-palette') { setPaletteOpen(prev => !prev); return; }
      if (shortcut === 'open' && !busy && !running) choose();
      if (shortcut === 'save' && document && !busy && !running) download('project');
      if (shortcut === 'scan' && canScan) scan();
      if (shortcut === 'scan-all' && canScan) scan('all');
      if (shortcut === 'translate-chapter' && api && document && !pendingPageId) translate(detectAll && pageCount > 1 ? 'chapter' : 'page');
      if (shortcut === 'next-overflow' && document) jumpToNextOverflow();
      if (shortcut === 'toggle-left' && document) setLeftCollapsed(v => !v);
      if (shortcut === 'toggle-right' && document) setRightCollapsed(v => !v);
      if (shortcut === 'cycle-view' && document) viewport.cycleMode();
      if (shortcut === 'auto-clean' && canScan) scan();
      if (shortcut === 'undo') {
        if (manualBridgeToast) { undoManualBridge(manualBridgeToast.batchId); }
        else { undo(); }
      }
      if (shortcut === 'redo') redo();
      if (shortcut === 'export' && document && !busy && !running) setExportOpen(true);
      if (shortcut === 'settings') setSettings({ section: 'translation' });
      if (shortcut === 'select') activateTool('select');
      if (shortcut === 'heal-brush') { setHealBrushMode('add'); setRightCollapsed(false); activateTool('heal-brush'); }
      if (shortcut === 'touchup-brush' && document) activateTool(tool === 'heal-touchup' ? 'select' : 'heal-touchup');
      if (shortcut === 'eraser') { setHealBrushMode('erase'); setRightCollapsed(false); activateTool('heal-brush'); }
      if (shortcut === 'manual-rect') activateTool('manual');
      if (shortcut === 'text') activateTool('text');
      if (shortcut === 'pan') {
        if (stage === 'clean') {
          if (healingStrokes.some(s => s.mode === 'add')) applyHealingRemove();
          else if (selectedLassoInfo) cleanLassoBubbles([selectedLassoInfo.id]);
          else if (uncleanedLassoBubbles.length > 0) cleanLassoBubbles(uncleanedLassoBubbles.map(b => b.id));
          else if (canCleanSelected) clean();
        } else {
          activateTool('pan');
        }
      }
      if (shortcut === 'mask') {
        if (inWorkspace && qolActionsRef.current.canMerge && !busy && !running) void qolActionsRef.current.mergeSelectedBoxes();
        else activateTool('mask-add');
      }
      if (shortcut === 'reorder' && inWorkspace && document && !busy && !running) void qolActionsRef.current.toggleReorderMode();
      if (shortcut === 'split' && inWorkspace && document && !busy && !running && qolActionsRef.current.canSplit) void qolActionsRef.current.splitSelectedBox();
      if (shortcut === 'zoom' && document) viewport.zoomBy(1.2);
      if (shortcut === 'view' && document) viewport.cycleMode();
      if (shortcut === 'pan-hold' && !heldTool.current) { heldTool.current = tool; setTool('pan'); }
    };
    const restoreTool = () => { if (heldTool.current) { setTool(heldTool.current); heldTool.current = null; } };
    const up = (event: KeyboardEvent) => { if (event.code === 'Space') restoreTool(); };
    window.addEventListener('keydown', key); window.addEventListener('keyup', up);
    window.addEventListener('blur', restoreTool);
    return () => { window.removeEventListener('keydown', key); window.removeEventListener('keyup', up); window.removeEventListener('blur', restoreTool); };
  });

  async function action(work: () => Promise<void>, label: string | null = null) { setError(''); setExportIssues(null); setSaveNotice(''); setBusy(true); setOperation(label); try { await work(); } catch (reason) { reportError(reason); } finally { setBusy(false); setOperation(null); setOperationProgress(undefined); } }
  const reconnect = () => void action(async () => { const client = await connect(); frames.clearCache(); await refresh(client, true); setApi(client); });
  async function flushEdits() { await sourceCommit.current; await typography.flush(); }
  const syncActiveProjectProgress = () => {
    if (!activeProjectId || !displayDocument) return;
    const dialogues = displayDocument.dialogues || [];
    const total = dialogues.length;
    const translatedCount = dialogues.filter(d => Boolean(d.text?.trim())).length;
    const approvedPageSet = approvedMap[displayDocument.pageId];
    const approvedCount = approvedPageSet ? approvedPageSet.size : 0;
    const completedCount = Math.max(translatedCount, approvedCount);
    const percent = total > 0 ? Math.min(100, Math.round((completedCount / total) * 100)) : 0;
    const status = percent === 100 ? 'approved' : percent > 0 ? 'in_progress' : 'detected';
    const statusLabel = percent === 100 ? '100% Approved & Cleaned' : percent > 0 ? `${percent}% In Progress` : 'Detected / Ready';
    updateProjectInfo(activeProjectId, {
      progressPercent: percent,
      status,
      statusLabel,
      lastActivePage: displayDocument.sourceName
    });
  };

  const registerOpenedPathInShelf = (pickedPath: string, nextState: State, imagePaths?: string[]) => {
    try {
      const segments = pickedPath.replace(/\\/g, '/').split('/').filter(Boolean);
      const rawName = segments[segments.length - 1] || nextState.document?.projectName || 'Untitled Manga';
      const seriesTitle = rawName.replace(/\.(png|jpe?g|webp|bmp|yui|yuchiclean|mangaclean|cbz|zip|pdf)$/i, '') || rawName;
      let chapterNumber = 1;
      const numMatch = seriesTitle.match(/(?:ch(?:apter)?|bab|c|#)\s*[-_.]?\s*(\d+)/i) || seriesTitle.match(/(\d+)/);
      if (numMatch) {
        chapterNumber = parseInt(numMatch[1], 10) || 1;
      }
      const pages = nextState.chapter?.pages ?? [];
      const pagesCount = pages.length || (nextState.document ? 1 : 0);
      const rawThumb = pages[0]?.thumbnail;
      const coverImage = thumbDataUrl(rawThumb) ?? undefined;
      const completedPages = pages.filter(p => p.cleaned || p.translated).length;
      const progressPercent = pagesCount > 0 ? Math.round((completedPages / pagesCount) * 100) : 0;
      const status =
        pagesCount > 0 && completedPages >= pagesCount
          ? 'approved'
          : completedPages > 0
            ? 'in_progress'
            : 'detected';
      const statusLabel =
        status === 'approved'
          ? 'Selesai'
          : status === 'in_progress'
            ? `Diproses (${completedPages}/${pagesCount} hal)`
            : `${pagesCount} halaman · Siap dikerjakan`;

      let recordedId: string | null = null;
      if (bindingProjectIdRef.current) {
        const boundId = bindingProjectIdRef.current;
        bindingProjectIdRef.current = null;
        addOrUpdateRecentProject({
          id: boundId,
          seriesTitle,
          chapterTitle: `Chapter ${chapterNumber}`,
          chapterNumber,
          folderPath: pickedPath,
          imagePaths: imagePaths && imagePaths.length > 1 ? imagePaths : undefined,
          coverImage,
          pagesCount,
          completedPages,
          progressPercent,
          status,
          statusLabel,
        });
        setActiveProjectId(boundId);
        recordedId = boundId;
      } else {
        const list = addOrUpdateRecentProject({
          seriesTitle,
          chapterTitle: `Chapter ${chapterNumber}`,
          chapterNumber,
          folderPath: pickedPath,
          imagePaths: imagePaths && imagePaths.length > 1 ? imagePaths : undefined,
          coverImage,
          pagesCount,
          completedPages,
          progressPercent,
          status,
          statusLabel,
          sourceLang: 'JA',
          targetLang: 'ID',
          preset: 'Seinen High-Detail',
        });
        if (list.length > 0) {
          setActiveProjectId(list[0].id);
          recordedId = list[0].id;
        }
      }

      // Non-blocking check: if parent volume folder has a cover image (e.g. `Vol 4/Poster...jpg`), apply it automatically
      if (recordedId && pickedPath && api) {
        const targetId = recordedId;
        void api
          .getCoverThumb(pickedPath)
          .then(res => {
            if (res.coverImage) {
              updateProjectInfo(targetId, {
                coverImage: res.coverImage,
                coverSource: res.isVolumeCover ? 'volume' : 'page',
              });
            }
          })
          .catch(() => {});
      }
    } catch {
      // Fallback silently if metadata extraction fails
    }
  };

  const resetSelection = () => { setActiveLayer(null); setSelected(new Set()); setSelectedTextIds(new Set()); setReorderMode(false); setReorderQueue([]); setActiveTextId(null); setSelectedDialogueId(null); typography.select(null); setPreview(null); setMaskUrl(null); setManualRect(null); setNewDialogue(''); };

  const openDiskPaths = (paths: string[], options?: { append?: boolean; label?: string }) => {
    const cleanPaths = paths.map(p => p.trim()).filter(Boolean);
    if (!cleanPaths.length || jobActive) return;
    const append = Boolean(options?.append);
    const discard = !append && Boolean(displayDocument?.dirty);
    if (!append && discard && !window.confirm('Open another project and discard unsaved changes?')) return;
    const primaryPath =
      cleanPaths.length === 1
        ? cleanPaths[0]
        : (cleanPaths[0].replace(/\\/g, '/').split('/').slice(0, -1).join('/') || cleanPaths[0]);
    const opLabel =
      options?.label ||
      (append
        ? `Adding ${cleanPaths.length} file${cleanPaths.length === 1 ? '' : 's'}…`
        : cleanPaths.length === 1
          ? 'Opening manga…'
          : `Opening ${cleanPaths.length} files…`);
    void action(async () => {
      await flushEdits();
      await typography.abandon();
      const client = api ?? await connect();
      setApi(client);
      setOperation(opLabel);
      setOperationProgress(undefined);
      const next =
        cleanPaths.length === 1 && !append
          ? await client.openPath(cleanPaths[0], discard)
          : await client.openPaths(cleanPaths, { append, discard });
      frames.clearCache();
      if (!append) {
        registerOpenedPathInShelf(primaryPath, next, cleanPaths.length > 1 ? cleanPaths : undefined);
      }
      await refresh(client, true, next, () => {
        resetSelection();
        setQueuedPages(new Set());
        if (!append) setDetectAll(false);
        setTool('select');
        viewport.reset();
        setStage('clean');
        setPcdStage('cleaned');
        viewport.update({ mode: 'onion', peek: false });
        setActiveView('workspace');
      });
    }, opLabel);
  };

  const openDiskPathsRef = useRef(openDiskPaths);
  openDiskPathsRef.current = openDiskPaths;
  const lastNativeDropAtRef = useRef<number>(0);
  const dropContextRef = useRef({
    blocked: false,
    inWorkspaceWithDoc: false,
  });
  dropContextRef.current = {
    blocked: Boolean(
      busy ||
        jobActive ||
        running ||
        settings ||
        exportOpen ||
        paletteOpen ||
        manualBridgeOpen ||
        glossaryOpen ||
        textEditor
    ),
    inWorkspaceWithDoc: activeView === 'workspace' && Boolean(document),
  };

  useEffect(() => {
    if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void (async () => {
      try {
        const stop = await getCurrentWebview().onDragDropEvent(event => {
          if (disposed || event.payload.type !== 'drop') return;
          if (dropContextRef.current.blocked) return;
          const droppedPaths = (event.payload.paths ?? []).map(p => p.trim()).filter(Boolean);
          if (!droppedPaths.length) return;
          let overStrip = false;
          if (dropContextRef.current.inWorkspaceWithDoc && event.payload.position) {
            const dpr = window.devicePixelRatio || 1;
            const cssX = event.payload.position.x / dpr;
            const cssY = event.payload.position.y / dpr;
            const el = window.document.elementFromPoint(cssX, cssY) as HTMLElement | null;
            overStrip = Boolean(el?.closest?.('.chapter-navigator'));
          }
          lastNativeDropAtRef.current = Date.now();
          openDiskPathsRef.current(droppedPaths, { append: overStrip });
        });
        if (disposed) stop();
        else unlisten = stop;
      } catch {
        // Fallback silently to HTML5 drop + backend recent_imports cache
      }
    })();
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // Persist C4 translate mode preference
  useEffect(() => {
    try {
      localStorage.setItem('yuchi-translate-only-empty', String(onlyEmptyOrChanged));
    } catch {}
  }, [onlyEmptyOrChanged]);

  // C2: Check for crash-recovery autosave snapshot when Home Screen is active with no loaded chapter
  useEffect(() => {
    if (!api || displayDocument) return;
    let cancelled = false;
    void api
      .getAutosaveStatus()
      .then(status => {
        if (!cancelled) setAutosaveStatus(status);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [api, displayDocument, activeView]);

  // C2: Periodic silent background autosave (configurable via Settings -> Auto-Save)
  const autosaveStateRef = useRef({ dirty: false, blocked: false });
  autosaveStateRef.current = {
    dirty: Boolean(state.chapter?.dirty || displayDocument?.dirty),
    blocked: Boolean(busy || jobActive || running),
  };
  useEffect(() => {
    if (!api || autoSaveIntervalSec <= 0) return;
    const timer = window.setInterval(() => {
      if (!autosaveStateRef.current.dirty || autosaveStateRef.current.blocked) return;
      void api.saveAutosaveSnapshot().catch(() => {});
    }, autoSaveIntervalSec * 1000);
    return () => window.clearInterval(timer);
  }, [api, autoSaveIntervalSec]);

  const restoreAutosaveSession = () => {
    if (!api || busy || jobActive) return;
    void action(async () => {
      const next = await api.restoreAutosave();
      frames.clearCache();
      setAutosaveStatus({ available: false });
      await refresh(api, true, next, () => {
        resetSelection();
        setQueuedPages(new Set());
        setTool('select');
        viewport.reset();
        setActiveView('workspace');
      });
      setSaveNotice('Sesi autosave berhasil dipulihkan. Tekan Ctrl+S untuk menyimpan permanen.');
    }, 'Memulihkan sesi autosave…');
  };

  const dismissAutosaveSession = () => {
    setAutosaveStatus({ available: false });
    if (api) void api.clearAutosave().catch(() => {});
  };

  const choose = () => {
    appendImport.current = false;
    if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
      void (async () => {
        const picked = await pickOpenFiles({ multiple: true, title: 'Buka Manga atau Proyek' });
        if (!picked.length) return;
        openDiskPaths(picked, { append: false });
      })();
      return;
    }
    fileInput.current?.click();
  };
  const chooseFolder = () => {
    appendImport.current = false;
    if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
      void (async () => {
        const picked = await pickExportDirectory(undefined, 'Pilih Folder Manga');
        if (!picked) return;
        openDiskPaths([picked], { append: false, label: 'Opening folder…' });
      })();
      return;
    }
    folderInput.current?.click();
  };
  const addPages = () => {
    appendImport.current = true;
    if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
      void (async () => {
        const picked = await pickOpenFiles({ multiple: true, title: 'Tambah Halaman Manga' });
        if (!picked.length) return;
        openDiskPaths(picked, { append: true });
      })();
      return;
    }
    fileInput.current?.click();
  };
  const addFolder = () => {
    appendImport.current = true;
    if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
      void (async () => {
        const picked = await pickExportDirectory(undefined, 'Tambah Folder Manga');
        if (!picked) return;
        openDiskPaths([picked], { append: true, label: 'Adding folder…' });
      })();
      return;
    }
    folderInput.current?.click();
  };
  const onFiles = (files: File[], options?: { append?: boolean }) => {
    if (!files.length || jobActive) return;
    if (Date.now() - lastNativeDropAtRef.current < 800) return;
    const append = options?.append ?? appendImport.current;
    const isContainerName = (name: string) => /\.(yui|yuchiclean|mangaclean|cbz|zip|pdf)$/i.test(name);
    const openingProject = !append && files.length === 1 && /\.(yui|yuchiclean|mangaclean)$/i.test(files[0].name);
    const openingContainer = !append && files.length === 1 && isContainerName(files[0].name);
    const discard = Boolean(displayDocument?.dirty);
    if (!append && discard && !window.confirm('Open another project and discard unsaved changes?')) return;
    void action(async () => {
      await flushEdits();
      await typography.abandon();
      const client = api ?? await connect();
      setApi(client);
      let next: State;
      if (openingContainer) {
        setOperation(openingProject ? 'Opening project…' : `Importing ${files[0].name}…`);
        setOperationProgress(undefined);
        next = await client.upload(files[0], discard);
      } else {
        const sortedFiles = naturalSortFiles(files);
        setOperation(`Importing ${sortedFiles.length} file${sortedFiles.length === 1 ? '' : 's'}…`);
        setOperationProgress(undefined);
        next = await client.uploadPages(sortedFiles, append, discard);
      }
      frames.clearCache();
      // Auto-detect project metadata & thumbnail for real persistent card history
      try {
        const sortedFiles = naturalSortFiles(files);
        const firstFile = sortedFiles[0];
        const relPath = (firstFile as any)?.webkitRelativePath || '';
        const folderName = relPath.includes('/') ? relPath.split('/')[0] : '';
        const seriesTitle = folderName || firstFile.name.replace(/\.[^/.]+$/, '');
        let chapterNumber = 1;
        const numMatch = seriesTitle.match(/(?:ch(?:apter)?|c|#)\s*[-_.]?\s*(\d+)/i) || seriesTitle.match(/(\d+)/);
        if (numMatch) {
          chapterNumber = parseInt(numMatch[1], 10) || 1;
        }
        const rawFolderPath =
          ((firstFile as any)?.path
            ? ((firstFile as any).path.replace(/\\/g, '/').split('/').slice(0, -1).join('/') || (firstFile as any).path)
            : '') ||
          next.chapter?.savedPath ||
          next.document?.savedPath ||
          '';
        let coverImage: string | undefined = (firstFile as any)?.path;
        if (!coverImage && /\.(png|jpe?g|webp)$/i.test(firstFile.name)) {
          coverImage = await createThumbnailDataUrl(firstFile);
        }
        if (!coverImage && next.chapter?.pages?.[0]?.thumbnail) {
          coverImage = thumbDataUrl(next.chapter.pages[0].thumbnail) ?? undefined;
        }
        const resolvedPagesCount = next.chapter?.pages?.length || sortedFiles.length;
        if (bindingProjectIdRef.current) {
          const boundId = bindingProjectIdRef.current;
          bindingProjectIdRef.current = null;
          addOrUpdateRecentProject({
            id: boundId,
            seriesTitle,
            chapterTitle: `Chapter ${chapterNumber}`,
            chapterNumber,
            folderPath: rawFolderPath,
            coverImage,
            pagesCount: resolvedPagesCount,
            status: 'detected',
            statusLabel: 'Detected / Ready',
            imagePaths: sortedFiles.map(f => (f as any)?.path || f.name)
          });
          setActiveProjectId(boundId);
        } else {
          const list = addOrUpdateRecentProject({
            seriesTitle,
            chapterTitle: `Chapter ${chapterNumber}`,
            chapterNumber,
            folderPath: rawFolderPath,
            coverImage,
            pagesCount: resolvedPagesCount,
            status: 'detected',
            statusLabel: 'Detected / Pending Review',
            sourceLang: 'JA',
            targetLang: 'ID',
            preset: 'Seinen High-Detail',
            imagePaths: sortedFiles.map(f => (f as any)?.path || f.name)
          });
          if (list.length > 0) setActiveProjectId(list[0].id);
        }
      } catch {
        // Fallback silently if metadata extraction fails
      }
      await refresh(client, true, next, () => {
        resetSelection();
        setQueuedPages(new Set());
        if (!append) setDetectAll(false);
        setTool('select');
        viewport.reset();
        setStage('clean');
        setPcdStage('cleaned');
        viewport.update({ mode: 'onion', peek: false });
        setActiveView('workspace');
      });
    }, openingProject ? 'Opening project…' : `Importing ${files.length} images…`);
  };
  const switchPage = (id: string) => {
    if (!api || jobActive || (busy && !navigation.running)) return;
    const currentChapter = chapterRef.current;
    const clickedRow = currentChapter?.pages.find(p => p.id === id);
    const hasWarmFrame = Boolean(currentChapter && clickedRow && frames.peek(id, `${currentChapter.id}:${clickedRow.revision}`));
    if (hasWarmFrame) viewport.reset();
    setPendingPageId(id);
    let flushed = false;
    const load = () => navigation.request(id, async (target, current) => {
      const chapterNow = chapterRef.current;
      const targetRow = chapterNow?.pages.find(p => p.id === target);
      const targetWarm = Boolean(chapterNow && targetRow && frames.peek(target, `${chapterNow.id}:${targetRow.revision}`));
      if (chapterNow && targetRow && !targetWarm) {
        const expectedKey = `${chapterNow.id}:${targetRow.revision}`;
        const skipWorking = !targetRow.cleaned && targetRow.revision === 0;
        void frames.preload(api, target, expectedKey, { skipWorking }).catch(() => false);
      }
      if (!flushed) { await flushEdits(); flushed = true; }
      const rawNext = await api.activatePage(target);
      const next = mergeChapterThumbnails(chapterRef.current, rawNext);
      if (next.document?.pageId !== target) throw new Error('Backend returned a different page. Retry navigation.');
      if (current()) await refresh(api,true,next,()=>{resetSelection(); if (!targetWarm) viewport.reset();},false,true);
    });
    const runNavigation = async () => {
      try {
        await load();
      } catch (reason) {
        if (!(reason instanceof ApiError) || reason.reconnectable) {
          setApi(null);
        }
        reportError(reason);
      } finally {
        setPendingPageId(null);
      }
    };
    if (navigation.running) { void load().catch(()=>{}); return; }
    void runNavigation();
  };
  const scan = (scope = detectAll ? 'all' : 'current') => { if (canScan && api) void action(async () => { await flushEdits(); setPreview(null);setMaskUrl(null);
    if (detectionMode === 'bubble') frames.clearCache();
    const ids = processingPageIds(scope,state.chapter,queuedPages);
    const pageIds = ids.length ? ids : (document?.pageId ? [document.pageId] : []);
    const count = pageIds.length || 1;
    const initialLabel = count === 1
      ? (detectionMode === 'text' ? 'Detecting text…' : 'Detecting bubbles…')
      : (detectionMode === 'text' ? `Detecting text (1/${count})…` : `Detecting bubbles (1/${count})…`);
    setOperation(initialLabel);
    setOperationProgress(0);
    const inpaintMethodParam = inpaintEngine === 'opencv' ? 'telea' : 'lama';
    const job = detectionMode === 'text'
      ? await api.post<Job>('/v1/detect-text', {
          provider,
          ids,
          include_free_text: includeFreeText,
          inpaint_method: inpaintMethodParam,
          dilation: healingDilation,
          auto_white_halo: autoWhiteHalo,
        })
      : await api.post<Job>('/v1/process', {
          provider,
          ids,
          skip_ocr: true,
          output_mode: composition.text_mode ?? 'clean',
          inpaint_method: inpaintMethodParam,
          dilation: healingDilation,
          auto_white_halo: autoWhiteHalo,
        });
    setState(previous => ({...previous,job}));
  }); };
  const translate = (scope: 'bubble' | 'text' | 'page' | 'chapter') => {
    if (!api || !document || busy || jobActive) return;
    void action(async () => {
      const config = await api.get<TranslationSettings>('/v1/translation/capabilities');
      if (!config.configured) {
        setSettings({ section: 'translation', needsGeminiKey: true });
        return;
      }
      await flushEdits(); setPreview(null); setMaskUrl(null);
      const job = await api.post<Job>('/v1/translation/start', { pageId: document.pageId, scope,
        bubbleId: scope === 'bubble' ? active?.id : undefined, regionId: scope === 'text' ? activeText?.id : undefined,
        textOnly: detectionMode === 'text' && scope !== 'bubble',
        only_empty_or_changed: onlyEmptyOrChanged });
      setState(previous => ({ ...previous, job }));
    }, 'Preparing translation…');
  };
  const deleteTextRegion = (id?: string) => {
    const targetId = id || activeText?.id;
    if (!api || !targetId || busy || jobActive) return;
    void action(async () => {
      await flushEdits();
      const next = await api.post<State>(`/v1/text-regions/${encodeURIComponent(targetId)}/delete`);
      setActiveTextId(null);
      resetSelection();
      await refresh(api, true, next, undefined, true);
    });
  };
  const deletePage = (pageId: string) => {
    if (!api || busy || jobActive || !state.chapter || state.chapter.pages.length <= 1) return;
    const deletingActive = pageId === (pendingPageId ?? state.chapter.activePageId);
    void action(async () => {
      await flushEdits();
      await typography.abandon();
      const next = await api.post<State>(`/v1/pages/${encodeURIComponent(pageId)}/delete`);
      frames.clearCache();
      setQueuedPages(previous => {
        if (!previous.has(pageId)) return previous;
        const updated = new Set(previous);
        updated.delete(pageId);
        return updated;
      });
      setApprovedMap(previous => {
        if (!(pageId in previous)) return previous;
        const updated = { ...previous };
        delete updated[pageId];
        return updated;
      });
      await refresh(api, deletingActive, next, deletingActive ? () => { resetSelection(); viewport.reset(); } : undefined, deletingActive);
      setSaveNotice('Halaman berhasil dihapus.');
    }, 'Menghapus halaman…');
  };
  const deletePages = (ids: string[]) => {
    if (!api || busy || jobActive || !state.chapter || !ids.length || state.chapter.pages.length - ids.length < 1) return;
    const activeId = pendingPageId ?? state.chapter.activePageId;
    const deletingActive = Boolean(activeId && ids.includes(activeId));
    void action(async () => {
      await flushEdits();
      await typography.abandon();
      const next = await api.deletePages(ids);
      frames.clearCache();
      setQueuedPages(previous => {
        const updated = new Set(previous);
        ids.forEach(id => updated.delete(id));
        return updated;
      });
      setApprovedMap(previous => {
        const updated = { ...previous };
        ids.forEach(id => delete updated[id]);
        return updated;
      });
      await refresh(api, deletingActive, next, deletingActive ? () => { resetSelection(); viewport.reset(); } : undefined, deletingActive);
      setSaveNotice(`${ids.length} halaman berhasil dihapus.`);
    }, 'Menghapus halaman terpilih…');
  };
  const reorderPages = (ids: string[]) => {
    if (!api || busy || jobActive || !state.chapter) return;
    void action(async () => {
      await flushEdits();
      const next = await api.reorderPages(ids);
      await refresh(api, false, next);
      setSaveNotice('Urutan halaman diperbarui.');
    });
  };
  const deleteActiveBubble = () => {
    if (!api || !document || !active || busy || jobActive) return;
    void action(async () => {
      await flushEdits();
      const next = await api.post<State>(`/v1/bubbles/${active.id}/delete`, { pageId: document.pageId });
      resetSelection();
      await refresh(api, true, next, undefined, true);
    });
  };
  const addManualBubble = () => {
    if (!api || !document || !manualRect || busy || jobActive) return;
    void action(async () => {
      await flushEdits();
      const next = await api.post<State>('/v1/bubbles/manual', { pageId: document.pageId, rect: manualRect });
      setState(next); setManualRect(null); setTool('select');
      const created = next.document?.bubbles.at(-1);
      if (created) selectFromScript(created.id, false);
    });
  };
  const deleteManualBubble = () => {
    if (!api || !document || !active?.manualRegion || active.hasAppliedMask || busy || jobActive) return;
    void action(async () => {
      await flushEdits();
      setState(await api.post<State>(`/v1/bubbles/${active.id}/delete-manual`, { pageId: document.pageId }));
      resetSelection();
    });
  };
  const cleanLassoBubbles = (ids: string[]) => {
    if (!api || !document || !ids.length || composition.artwork_locked || busy || running || jobActive) return;
    void action(async () => {
      await flushEdits();
      const res = await api.post<{
        state: State;
        result: { method: string; cleanedCount: number; changedPixels: number; solidCount: number; lamaCount: number };
      }>('/v1/bubbles/clean-batch', {
        pageId: document.pageId,
        ids,
        method,
        dilation: healingDilation,
        autoWhiteHalo,
      });
      setPreview(null);
      setMaskUrl(null);
      setShowMask(false);
      setTool('select');
      await refresh(api, true, res.state, undefined, true);
      const count = res.result?.cleanedCount ?? ids.length;
      const detail =
        res.result?.lamaCount && res.result?.solidCount
          ? 'Solid + LaMa'
          : res.result?.lamaCount
            ? 'LaMa ONNX'
            : 'Solid Fill cepat';
      setSaveNotice(`Lasso dibersihkan (${count} kotak · ${detail}). Kotak tetap aktif untuk Translate/Typeset.`);
    }, ids.length > 1 ? `Membersihkan ${ids.length} kotak Lasso…` : 'Membersihkan kotak Lasso…');
  };
  const removeLassoBubble = (id: string) => {
    if (!api || !document || busy || running || jobActive) return;
    void action(async () => {
      await flushEdits();
      const next = await api.post<State>(`/v1/bubbles/${encodeURIComponent(id)}/delete`, { pageId: document.pageId });
      resetSelection();
      await refresh(api, true, next, undefined, true);
    }, 'Menghapus kotak Lasso…');
  };
  const saveSource = () => {
    if (!api || busy || running) return;
    const value = activeText ? manualDraft : text;
    const originalValue = activeText ? sourceValue(activeText) : '';
    if (value === originalValue || (!activeText && !active && !manualRect)) return;
    const targetPage = document?.pageId;
    const client = api, identifier = activeText?.id, bubble = active?.id ?? null, rect = manualRect ?? active?.rect;
    const pending = sourceCommit.current.catch(()=>{}).then(async () => {
      const next = identifier ? await client.post<State>(`/v1/text-regions/${identifier}`,{text:value}) : await client.post<State>('/v1/text-regions',{rect,text:value,bubbleId:bubble});
      setState(previous => previous.document?.pageId===targetPage ? {...next,job:previous.job} : previous);
      if(!identifier)setActiveTextId(next.document?.textRegions.at(-1)?.id ?? null);
    });
    sourceCommit.current = pending;void pending.catch(reportError);
  };
  const requestSelectionPreview = (client: Api) => {
    if (detectionMode === 'text' && activeLayer === 'source' && activeText && document) {
      return client.post<Preview>(`/v1/text-regions/${encodeURIComponent(activeText.id)}/preview`, { pageId: document.pageId });
    }
    if (tool === 'manual' && manualRect) return client.post<Preview>('/v1/manual/preview', { rect: manualRect });
    if (selected.size > 1) return client.post<Preview>('/v1/bubbles/preview', { ids: [...selected] });
    return client.post<Preview>(`/v1/bubbles/${active!.id}/preview`);
  };
  const clampPoints = (points: Point[]) =>
    document
      ? points.map(point => [
          Math.max(0, Math.min(document.width - 1, Math.round(point.x))),
          Math.max(0, Math.min(document.height - 1, Math.round(point.y))),
        ])
      : [];
  const editMask = (points: Point[]) => {
    if (!api || !document || busy || running) return;
    const clamped = clampPoints(points);
    if (!clamped.length) return;
    if (tool === 'heal-touchup') {
      void action(async () => {
        await flushEdits();
        await api.post('/v1/healing/direct', {
          pageId: document.pageId,
          mode: 'touchup',
          radius: brushRadius,
          points: clamped,
          color: pureColor,
          protectBorder: protectBubbleBorder,
          autoSample: true,
        });
        await refresh(api, true);
      }, null);
      return;
    }
    if (tool === 'heal-pure' || tool === 'heal-restore') {
      void action(async () => {
        await flushEdits();
        const mode = tool === 'heal-pure' ? 'paint' : 'restore';
        await api.post('/v1/healing/direct', {
          pageId: document.pageId,
          mode,
          radius: brushRadius,
          points: clamped,
          color: pureColor,
        });
        await refresh(api, true);
      }, tool === 'heal-pure' ? 'Painting pure pixels…' : 'Restoring raw pixels…');
      return;
    }
    if (tool === 'heal-brush') {
      if (!autoHealOnRelease && preview) {
        void action(async () => {
          const result = await api.post<Preview>('/v1/preview/edit', {
            previewId: preview.id,
            mode: 'add',
            radius: brushRadius,
            points: clamped,
          });
          setPreview(result);
          const url = await api.image('preview-overlay');
          setMaskUrl(previous => { if (previous) URL.revokeObjectURL(previous); return url; });
          setShowMask(true);
        });
        return;
      }
      const strokePoints = clamped.map(([x, y]) => ({ x, y }));
      setHealingStrokes(prev => [...prev, { points: strokePoints, radius: brushRadius, mode: healBrushMode }]);
      return;
    }
    if (!preview) return;
    void action(async () => {
      const result = await api.post<Preview>('/v1/preview/edit', {
        previewId: preview.id,
        mode: tool === 'mask-erase' ? 'erase' : 'add',
        radius: brushRadius,
        points: clamped,
      });
      setPreview(result);
      const url = await api.image('preview-overlay');
      setMaskUrl(previous => { if (previous) URL.revokeObjectURL(previous); return url; });
      setShowMask(true);
    });
  };
  const clean = () => { if (api && canClean) void action(async () => {
    await flushEdits();
    const prepared = preview ?? await requestSelectionPreview(api);
    if(!prepared.maskPixels)throw new Error('The selected area has no valid cleaning mask. Correct the mask first.');
    await api.post('/v1/clean/confirm',{
      previewId:prepared.id,
      method,
      radius:3,
      dilation: healingDilation,
      autoWhiteHalo,
      contextPadding: healingContextPadding,
    });
    setPreview(null);setMaskUrl(null);setManualRect(null);setShowMask(false);setTool('select');await refresh(api,true);
  }, 'Cleaning selected pixels…'); };
  const handleRectComplete = (rect: [number, number, number, number]) => {
    setManualRect(rect);
    if (tool === 'text') {
      createDialogue(rect);
      return;
    }
    if (tool === 'manual' && api && document && !composition.artwork_locked && !busy && !running) {
      if (autoHealOnRelease) {
        void action(async () => {
          await flushEdits();
          await api.post('/v1/healing/roi', {
            pageId: document.pageId,
            rect,
            dilation: healingDilation,
            autoWhiteHalo,
            contextPadding: healingContextPadding,
            method,
          });
          setManualRect(null);
          await refresh(api, true);
        }, 'Smart ROI Rect Repair…');
      } else {
        void action(async () => {
          await flushEdits();
          const next = await api.post<State>('/v1/bubbles/manual', { pageId: document.pageId, rect });
          setState(next);
          setManualRect(null);
          setPreview(null);
          setMaskUrl(null);
          setShowMask(false);
          setShowBoxes(true);
          setTool('select');
          const createdBubble = next.document?.bubbles.at(-1);
          const createdRegion = createdBubble
            ? next.document?.textRegions.find(r => r.bubbleId === createdBubble.id) ?? next.document?.textRegions.at(-1)
            : next.document?.textRegions.at(-1);
          if (detectionMode === 'text' && createdRegion) {
            setActiveLayer('source');
            setSelectedDialogueId(null);
            typography.select(null);
            setActiveTextId(createdRegion.id);
            setSelectedTextIds(new Set([createdRegion.id]));
            setSelected(new Set(createdBubble ? [createdBubble.id] : []));
            setRightCollapsed(false);
          } else if (createdBubble) {
            setActiveLayer('bubble');
            setSelectedDialogueId(null);
            typography.select(null);
            setText('');
            setNewDialogue('');
            setSelected(new Set([createdBubble.id]));
            setActiveTextId(createdRegion?.id ?? null);
            setSelectedTextIds(createdRegion ? new Set([createdRegion.id]) : new Set());
            setRightCollapsed(false);
          }
          setSaveNotice('Kotak Lasso dibuat — atur panjang/lebar di kanvas, lalu klik "Hapus Isi Lasso" (H).');
        });
      }
    }
  };
  const selectBubble = (id: string, multi: boolean) => { if (!multi) setActiveTextId(null); setSelected(previous => { const next = multi ? new Set(previous) : new Set<string>(); if (next.has(id)) next.delete(id); else next.add(id); return next; }); setPreview(null); setMaskUrl(null); };
  const download = (kind: string) => {
    if (!api) return;
    void action(async () => {
      await flushEdits();
      const receipt = await api.save(kind);
      setState(receipt.state);
      if ((kind === 'project' || kind === 'yui') && receipt.path && activeProjectId) {
        const existing = loadRecentProjects().find(p => p.id === activeProjectId);
        const pageCountNow = receipt.state.chapter?.pages?.length ?? existing?.pagesCount ?? 1;
        if (!existing?.folderPath || pageCountNow <= 1) {
          updateProjectInfo(activeProjectId, {
            folderPath: receipt.path,
            imagePaths: undefined,
            isMissing: false,
          });
        }
      }
      const savedCount = receipt.savedPagesCount ?? 1;
      const prefix =
        kind === 'project'
          ? receipt.savedInCache
            ? 'Saved in app cache (not original file): '
            : (savedCount > 1 ? `Saved and verified (${savedCount} pages): ` : 'Saved and verified: ')
          : 'Exported and verified: ';
      setSaveNotice(prefix + receipt.path);
    });
  };
  const runExportBatchPreset = (formats: ExportBatchFormat[], range?: string, presetName?: string) => {
    if (!api || !document || !formats.length) return;
    const scope: 'page' | 'chapter' = state.chapter && state.chapter.pages.length > 1 ? 'chapter' : 'page';
    void action(async () => {
      await flushEdits();
      const doneLabels: string[] = [];
      for (let i = 0; i < formats.length; i++) {
        const fmt = formats[i];
        setOperation(`${presetName || 'Preset'} (${i + 1}/${formats.length}: ${fmt})…`);
        if (fmt === 'folder-jpg' || fmt === 'folder-png') {
          const kind = fmt === 'folder-jpg' ? 'jpeg' : 'png';
          const result = await api.post<{ directory: string; files: unknown[]; errors: Array<{ pageId: string; message: string }>; state: State }>('/v1/pages/export', { kind, ...(range ? { range } : {}) });
          setState(result.state);
          doneLabels.push(`${kind.toUpperCase()} folder (${result.files.length})`);
        } else if (fmt === 'cbz-jpg' || fmt === 'cbz-png') {
          const kind = fmt === 'cbz-jpg' ? 'jpeg' : 'png';
          await api.exportCbz(kind, scope, range);
          doneLabels.push(`CBZ`);
        } else if (fmt === 'pdf') {
          await api.exportPdf(scope, range);
          doneLabels.push('PDF');
        } else if (fmt === 'zip-png') {
          await api.exportZip('png', range);
          doneLabels.push('ZIP');
        } else if (fmt === 'psd') {
          await api.exportPsd(scope, range);
          doneLabels.push('PSD');
        } else if (fmt === 'krita') {
          await api.exportKrita(scope, range);
          doneLabels.push('Krita .ORA');
        } else if (fmt === 'yuipack') {
          await api.exportYuiPack(range);
          doneLabels.push('Paket .yuipack');
        }
      }
      setSaveNotice(`Preset "${presetName || 'Batch'}" selesai: ${doneLabels.join(' + ')}${range ? ` (${range})` : ''}.`);
    }, `Menjalankan preset ${presetName || 'export'}…`);
  };

  const exportChapterFolder = (kind: 'png' | 'jpeg', range?: string) => {
    if (!api || !document) return;
    void action(async () => {
      await flushEdits();
      const result = await api.post<{ directory: string; files: unknown[]; errors: Array<{ pageId: string; message: string }>; state: State }>('/v1/pages/export', { kind, ...(range ? { range } : {}) });
      setState(result.state);
      if (result.errors?.length) {
        setError(`${result.errors.length} page(s) failed export: ${result.errors[0].message}`);
      } else {
        setSaveNotice(`Exported ${result.files.length} page(s) to ${result.directory}`);
      }
    }, 'Exporting chapter folder…');
  };
  const exportChapterZip = (kind: 'png' | 'jpeg', range?: string) => {
    if (!api || !document) return;
    void action(async () => {
      await flushEdits();
      await api.exportZip(kind, range);
      setSaveNotice(`Exported verified ${kind.toUpperCase()} archive (.zip)${range ? ` (${range})` : ''}.`);
    }, 'Preparing ZIP archive…');
  };
  const exportChapterYuiPack = (range?: string) => {
    if (!api || !document) return;
    void action(async () => {
      await flushEdits();
      await api.exportYuiPack(range);
      setSaveNotice(`Berhasil mengemas paket proyek chapter (.yuipack)${range ? ` (${range})` : ''}.`);
    }, 'Mengemas .yuipack…');
  };
  const exportChapterCbz = (kind: 'png' | 'jpeg', range?: string) => {
    if (!api || !document) return;
    const scope = state.chapter && state.chapter.pages.length > 1 ? 'chapter' : 'page';
    void action(async () => {
      await flushEdits();
      await api.exportCbz(kind, scope, range);
      setSaveNotice(`Exported comic book archive (.cbz)${range ? ` (${range})` : ''}.`);
    }, 'Preparing .CBZ archive…');
  };
  const exportChapterPdf = (scope: 'page' | 'chapter', range?: string) => {
    if (!api || !document) return;
    void action(async () => {
      await flushEdits();
      await api.exportPdf(scope, range);
      setSaveNotice(`Exported PDF document (.pdf)${range ? ` (${range})` : ''}.`);
    }, 'Preparing .PDF document…');
  };
  const exportKritaOra = (scope: 'page' | 'chapter', range?: string) => {
    if (!api || !document) return;
    void action(async () => {
      await flushEdits();
      await api.exportKrita(scope, range);
      setSaveNotice(scope === 'chapter' || range ? `Exported Krita layered archive (.zip)${range ? ` (${range})` : ''}.` : 'Exported Krita layered file (.ora).');
    }, 'Building Krita layers (.ora)…');
  };
  const exportLayeredPsd = (scope: 'page' | 'chapter', range?: string) => {
    if (!api || !document) return;
    void action(async () => {
      await flushEdits();
      await api.exportPsd(scope, range);
      setSaveNotice(scope === 'chapter' || range ? `Exported layered PSD archive (.zip)${range ? ` (${range})` : ''}.` : 'Exported layered .PSD file.');
    }, 'Building layered .PSD…');
  };
  const changeComposition = (settings: PageComposition) => {
    if (!api || !document || busy || running || regionGesture) return;
    void action(async () => {
      await flushEdits();
      const next = await api.post<State>('/v1/composition', { pageId: document.pageId, settings });
      setPreview(null); setMaskUrl(null);
      if (tool.startsWith('mask-')) setTool('select');
      await refresh(api, Boolean(next.imagesChanged), next, undefined, true);
    });
  };
  const canScan = Boolean(api && document && !pendingPageId && !busy && !running && !regionGesture && !textEditor && !jobActive);
  const showTextClean = detectionMode === 'text' && activeLayer === 'source' && Boolean(activeText);
  const showsWorkingArtwork = showWorking && composition.text_mode !== 'overlay' && (composition.artwork ?? 'working') === 'working';
  const textCleanGuidance = detectionMode === 'text' ? textCleanHint({ showWorking, textMode: composition.text_mode, artwork: composition.artwork, artworkLocked: composition.artwork_locked }) : '';
  const headerCleanHint = detectionMode === 'text' ? (textCleanGuidance || (!showTextClean ? 'Select a text box on the Original canvas to clean.' : undefined)) : undefined;
  const cleanTarget = detectionMode === 'text' ? showTextClean && showsWorkingArtwork : tool === 'manual' ? manualRect : active;
  const canPrepareClean = Boolean(api && document && !pendingPageId && !composition.artwork_locked && !busy && !running && !regionGesture && !textEditor);
  const canPreview = canPrepareClean && Boolean(cleanTarget);
  const validTextPreview = !preview?.textRegionId || (showTextClean && showsWorkingArtwork && preview.textRegionId === activeText?.id);
  const canClean = canPrepareClean && validTextPreview && Boolean(preview ? preview.maskPixels : cleanTarget);
  const canCleanSelected = canClean && (detectionMode === 'bubble' ||
    showTextClean && showsWorkingArtwork && (!preview || preview.textRegionId === activeText?.id));
  const stepHistory = (direction: 'undo' | 'redo') => {
    if (!api || !(direction === 'undo' ? document?.canUndo : document?.canRedo) || busy || running) return;
    void action(async () => {
      await flushEdits();
      const prevW = document?.width;
      const prevH = document?.height;
      const next = await api.post<State>(`/v1/${direction}`);
      setPreview(null); setMaskUrl(null);
      if (tool.startsWith('mask-')) setTool('select');
      const dimsChanged = Boolean(next.sourceChanged) || (next.document != null && (next.document.width !== prevW || next.document.height !== prevH));
      if (dimsChanged) frames.clearCache();
      await refresh(api, next.imagesChanged !== false || dimsChanged, next, undefined, !dimsChanged);
    });
  };
  const undo = () => stepHistory('undo');
  const redo = () => stepHistory('redo');
  const undoManualBridge = (batchId: string) => {
    if (!api || busy || running) return;
    void action(async () => {
      const next = await api.post<State>('/v1/translation/manual/undo', { batchId });
      setManualBridgeToast(null);
      await refresh(api, false, next, undefined, true);
    });
  };
  const handleManualBridgeApplied = (receipt: ManualBridgeApplyReceipt) => {
    if (api && receipt.state) {
      void refresh(api, false, receipt.state, undefined, true);
    }
    setManualBridgeToast({
      batchId: receipt.batchId,
      appliedCount: receipt.appliedCount,
      skippedExistingCount: receipt.skippedExistingCount,
    });
  };
  useEffect(() => {
    if (!manualBridgeToast) return;
    const timer = window.setTimeout(() => setManualBridgeToast(null), 10_000);
    return () => window.clearTimeout(timer);
  }, [manualBridgeToast]);
  const activateTool = (next: Tool) => {
    if (((next === 'manual' || next === 'text') && (!document || !api || busy || running)) || (next.startsWith('mask-') && (!preview || busy || running)) || (next === 'mask-add' && preview?.textRegionId)) return;
    setTool(next);
    if (next === 'manual' || next === 'text') { setPreview(null); setMaskUrl(null); setRightCollapsed(false); }
    if (next === 'heal-brush' && api && !lamaWarmedRef.current) {
      lamaWarmedRef.current = true;
      void api.post('/v1/healing/warmup', {}).catch(() => { lamaWarmedRef.current = false; });
    }
  };
  const selectFromScript = (id: string, multi: boolean) => {
    setActiveLayer('bubble');
    setSelectedDialogueId(null); typography.select(null); setText(''); setNewDialogue(''); selectBubble(id, multi);
    const region = document?.textRegions.find(item => item.bubbleId === id);
    if (!multi) setSelectedTextIds(region ? new Set([region.id]) : new Set());
    setActiveTextId(region?.id ?? null);
    setRightCollapsed(false);
  };
  const selectTextRegion = (id: string) => {
    setActiveLayer('source');
    const region = document?.textRegions.find(item => item.id === id);
    if (!region) return;
    setSelectedDialogueId(null); typography.select(null); setActiveTextId(id); setSelectedTextIds(new Set([id])); setSelected(new Set(region.bubbleId ? [region.bubbleId] : []));
    setPreview(null); setMaskUrl(null); setManualRect(null); setTool('select');
    setRightCollapsed(false);
  };
  const selectTextMulti = (id: string, multi: boolean) => {
    if (!multi) { selectTextRegion(id); return; }
    setActiveLayer('source');
    setSelectedDialogueId(null); typography.select(null);
    setSelectedTextIds(prev => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id); else next.add(id);
      return next;
    });
    setActiveTextId(id);
    setPreview(null); setMaskUrl(null);
  };
  const selectDialogue = (id: string) => {
    setActiveLayer('dialogue');
    const dialogue = document?.dialogues.find(layer => layer.id === id);
    const sources = document?.textRegions.filter(region => region.bubbleId === dialogue?.bubble_id) ?? [];
    setSelectedDialogueId(id); typography.select(id);
    setActiveTextId(dialogue?.source_region_id ?? (sources.length === 1 ? sources[0].id : null));
    setSelected(new Set(dialogue?.bubble_id ? [dialogue.bubble_id] : [])); setText(''); setPreview(null); setMaskUrl(null); setManualRect(null);
    setTool('select'); setRightCollapsed(false);
  };
  const editDialogue = (id: string) => { selectDialogue(id); requestAnimationFrame(() => window.document.getElementById('typography-text')?.focus()); };
  const createDialogue = (rect?: RegionRect, value = '') => {
    if (!api || !document || busy || running) return;
    void action(async () => {
      await flushEdits();
      const region = rect ? null : activeText;
      const bubble = rect ? null : active;
      const area = rect ?? region?.rect ?? bubble?.rect ?? [Math.max(0, Math.floor((document.width-240)/2)), Math.max(0, Math.floor((document.height-160)/2)), Math.min(240, document.width), Math.min(160, document.height)];
      const result = await api.post<State>('/v1/dialogues', {
        ...defaultSpeechLettering(area[2], area[3], document.width, document.height),
        x: area[0],
        y: area[1],
        width: area[2],
        height: area[3],
        text: value,
        source_region_id: region?.id ?? null,
        bubble_id: region?.bubbleId ?? bubble?.id ?? null,
      });
      const created = result.document?.dialogues.find(text => !document.dialogues?.some(old => old.id === text.id));
      setState(result); if (created) editDialogue(created.id);
    });
  };
  const ensuringDialogueRef = useRef<{ key: string; promise: Promise<Dialogue | null> } | null>(null);
  const ensureDialogueForSelection = (
    initialPatch: Partial<Dialogue>,
    consumeQueuedPatch?: () => Partial<Dialogue> | null,
  ): Promise<Dialogue | null> => {
    if (!api || !document || running) return Promise.resolve(null);
    const targetPageId = document.pageId;
    const region = manualRect ? null : activeText;
    const bubble = manualRect ? null : (active ?? (region?.bubbleId ? document.bubbles.find(b => b.id === region.bubbleId) ?? null : null));
    const anchorKey = `${targetPageId}:${manualRect ? manualRect.join(',') : (region?.id ?? bubble?.id ?? 'free')}`;
    if (ensuringDialogueRef.current?.key === anchorKey) {
      return ensuringDialogueRef.current.promise;
    }
    const area = manualRect ?? region?.rect ?? bubble?.rect ?? [
      Math.max(0, Math.floor((document.width - 240) / 2)),
      Math.max(0, Math.floor((document.height - 160) / 2)),
      Math.min(240, document.width),
      Math.min(160, document.height),
    ];
    const requestPromise = (async (): Promise<Dialogue | null> => {
      try {
        const result = await api.post<State>('/v1/dialogues', {
          ...defaultSpeechLettering(area[2], area[3], document.width, document.height),
          x: area[0],
          y: area[1],
          width: area[2],
          height: area[3],
          text: typeof initialPatch.text === 'string' ? initialPatch.text : '',
          source_region_id: region?.id ?? null,
          bubble_id: bubble?.id ?? region?.bubbleId ?? null,
        });
        const existingIds = new Set(document.dialogues.map(item => item.id));
        const created = result.document?.dialogues.find(item => !existingIds.has(item.id)) ?? null;
        if (result.document && result.document.pageId === targetPageId) {
          const remainingPatch = consumeQueuedPatch?.();
          typography.configure(api, result.document, { state: setState, dirty: setTypographyDirty, error: reportError });
          if (created) {
            typography.select(created.id);
            if (remainingPatch && Object.keys(remainingPatch).length > 0) {
              typography.edit(created.id, remainingPatch);
            }
            setSelectedDialogueId(created.id);
          }
        }
        setState(previous => (previous.document?.pageId === targetPageId ? { ...result, job: previous.job } : previous));
        return created;
      } catch (reason) {
        reportError(reason);
        return null;
      } finally {
        if (ensuringDialogueRef.current?.key === anchorKey) {
          ensuringDialogueRef.current = null;
        }
      }
    })();
    ensuringDialogueRef.current = { key: anchorKey, promise: requestPromise };
    return requestPromise;
  };
  const deleteDialogue = (id: string) => { if (api) void action(async () => { await flushEdits(); setState(await api.post<State>(`/v1/dialogues/${encodeURIComponent(id)}/delete`)); setSelectedDialogueId(null); }); };
  const deleteBubbleById = (id: string) => {
    if (!api || !document) return;
    void action(async () => {
      await flushEdits();
      const next = await api.post<State>(`/v1/bubbles/${encodeURIComponent(id)}/delete`, { pageId: document.pageId });
      await refresh(api, true, next, () => {
        setSelected(prev => {
          const copy = new Set(prev);
          copy.delete(id);
          return copy;
        });
      }, true);
    }, 'Removing bubble…');
  };
  const reorderBubbleByOffset = (id: string, direction: 'up' | 'down') => {
    if (!api || !document) return;
    const ids = document.bubbles.map(b => b.id);
    const idx = ids.indexOf(id);
    if (idx < 0) return;
    const targetIdx = direction === 'up' ? idx - 1 : idx + 1;
    if (targetIdx < 0 || targetIdx >= ids.length) return;
    const nextIds = [...ids];
    [nextIds[idx], nextIds[targetIdx]] = [nextIds[targetIdx], nextIds[idx]];
    void action(async () => {
      await flushEdits();
      const next = await api.post<State>('/v1/bubbles/reorder', { pageId: document.pageId, ids: nextIds });
      setState(previous => ({ ...next, job: previous.job }));
    });
  };
  const toggleDialogueVisible = (id: string, nextVisible: boolean) => {
    typography.edit(id, { visible: nextVisible });
    void typography.flush().catch(() => {});
  };

  const currentPageId = document?.pageId ?? '';
  const approvedBubbles = useMemo(() => approvedMap[currentPageId] ?? new Set<string>(), [approvedMap, currentPageId]);
  const bubbleStatuses = useMemo(() => {
    const map: Record<string, 'raw' | 'draft' | 'done' | 'error' | 'excluded'> = {};
    if (!document) return map;
    for (const b of document.bubbles) {
      if (b.excluded) { map[b.id] = 'excluded'; continue; }
      const d = document.dialogues?.find(item => item.bubble_id === b.id);
      const render = d ? typographyLive.layers[d.id] : undefined;
      if (render?.overflow) { map[b.id] = 'error'; continue; }
      if (approvedBubbles.has(b.id)) { map[b.id] = 'done'; continue; }
      if (d?.text?.trim() || b.cleaning === 'Cleaned') { map[b.id] = 'draft'; continue; }
      map[b.id] = 'raw';
    }
    return map;
  }, [document, approvedBubbles, typographyLive.layers]);

  const cycleBubble = (offset: 1 | -1) => {
    if (!document) return;
    const validBubbles = document.bubbles.filter(b => !b.excluded);
    if (detectionMode === 'bubble' && validBubbles.length) {
      const currentIndex = active ? validBubbles.findIndex(b => b.id === active.id) : -1;
      const nextIndex = currentIndex < 0
        ? (offset > 0 ? 0 : validBubbles.length - 1)
        : (currentIndex + offset + validBubbles.length) % validBubbles.length;
      const target = validBubbles[nextIndex];
      if (target) {
        selectFromScript(target.id, false);
        const [bx, by, bw, bh] = target.rect;
        viewport.update({
          pan: {
            x: bx + bw / 2 - document.width / 2,
            y: by + bh / 2 - document.height / 2,
          }
        });
        requestAnimationFrame(() => {
          const input = window.document.getElementById('typography-text') as HTMLTextAreaElement | null;
          if (input) {
            input.focus();
            input.setSelectionRange(input.value.length, input.value.length);
          }
        });
      }
      return;
    }

    const orderedRegions = activeOrderIds
      .map(id => document.textRegions.find(r => r.id === id))
      .filter((r): r is TextRegion => Boolean(r));
    const orderedDialogues = orderedRegions.length ? [] : (document.dialogues ?? []);
    if (orderedRegions.length) {
      const currentRegionId = activeText?.id ?? activeDialogue?.source_region_id ?? null;
      const currentIndex = currentRegionId ? orderedRegions.findIndex(r => r.id === currentRegionId) : -1;
      const nextIndex = currentIndex < 0
        ? (offset > 0 ? 0 : orderedRegions.length - 1)
        : (currentIndex + offset + orderedRegions.length) % orderedRegions.length;
      const target = orderedRegions[nextIndex];
      if (target) {
        const linkedDlg = document.dialogues?.find(d => d.source_region_id === target.id);
        if (linkedDlg) selectDialogue(linkedDlg.id);
        else selectTextRegion(target.id);
        const [rx, ry, rw, rh] = target.rect;
        viewport.update({
          pan: {
            x: rx + rw / 2 - document.width / 2,
            y: ry + rh / 2 - document.height / 2,
          },
        });
        requestAnimationFrame(() => {
          const input = window.document.getElementById('typography-text') as HTMLTextAreaElement | null;
          if (input) {
            input.focus();
            input.setSelectionRange(input.value.length, input.value.length);
          }
        });
      }
    } else if (orderedDialogues.length) {
      const currentIndex = activeDialogue ? orderedDialogues.findIndex(d => d.id === activeDialogue.id) : -1;
      const nextIndex = currentIndex < 0
        ? (offset > 0 ? 0 : orderedDialogues.length - 1)
        : (currentIndex + offset + orderedDialogues.length) % orderedDialogues.length;
      const target = orderedDialogues[nextIndex];
      if (target) {
        selectDialogue(target.id);
        viewport.update({
          pan: {
            x: target.x + target.width / 2 - document.width / 2,
            y: target.y + target.height / 2 - document.height / 2,
          },
        });
        requestAnimationFrame(() => {
          const input = window.document.getElementById('typography-text') as HTMLTextAreaElement | null;
          if (input) {
            input.focus();
            input.setSelectionRange(input.value.length, input.value.length);
          }
        });
      }
    }
  };

  const approveAndAdvance = () => {
    const targetId = active?.id ?? activeText?.id ?? activeDialogue?.id;
    if (!targetId || !document) return;
    setApprovedMap(prev => {
      const set = new Set(prev[currentPageId] ?? []);
      set.add(targetId);
      return { ...prev, [currentPageId]: set };
    });
    if (newDialogue.trim() && !activeDialogue) {
      createDialogue(undefined, newDialogue);
    } else if (activeDialogue) {
      void typography.flush().catch(() => {});
    }
    cycleBubble(1);
  };

  const unapproveActiveBubble = () => {
    if (active && approvedBubbles.has(active.id)) {
      setApprovedMap(prev => {
        const set = new Set(prev[currentPageId] ?? []);
        set.delete(active.id);
        return { ...prev, [currentPageId]: set };
      });
    }
  };

  useEffect(() => {
    if (!showDebugOverlay || !api || !document?.pageId) {
      setDebugOverlay(null);
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      void api
        .get<TypographyDebugOverlay>('/v1/typography/debug-overlay')
        .then(res => {
          if (!cancelled) setDebugOverlay(res);
        })
        .catch(() => {});
    }, 60);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [showDebugOverlay, api, document?.pageId, document?.revision, document?.bubbles?.length, typographyLive.layers]);

  // Cross-page QA overflow scan across ALL pages in the chapter (cached per page revision in Rust)
  const chapterPagesKey = state.chapter?.pages?.map(p => `${p.id}:${p.revision}`).join('|') ?? '';
  useEffect(() => {
    if (!api || !document?.pageId) {
      setQaReport(null);
      return;
    }
    let cancelled = false;
    const delay = stage === 'qa' ? 40 : 260;
    const timer = setTimeout(() => {
      void api
        .get<ChapterQaReport>('/v1/qa/overflow')
        .then(res => {
          if (!cancelled) setQaReport(res);
        })
        .catch(() => {});
    }, delay);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [api, stage, document?.pageId, document?.revision, chapterPagesKey]);

  // Complete cross-page QA jump once target page finishes loading
  useEffect(() => {
    const pending = pendingQaJumpRef.current;
    if (!pending || !document || document.pageId !== pending.pageId) return;
    pendingQaJumpRef.current = null;
    const target = document.dialogues.find(d => d.id === pending.dialogueId);
    if (!target) return;
    selectDialogue(target.id);
    setShowTypography(true);
    setShowSelection(true);
    viewport.update({
      pan: {
        x: target.x + target.width / 2 - document.width / 2,
        y: target.y + target.height / 2 - document.height / 2,
      },
    });
    requestAnimationFrame(() => window.document.getElementById('typography-text')?.focus());
  }, [document?.pageId, document?.revision]);

  const currentBubbleNumber = active && document ? document.bubbles.indexOf(active) + 1 : null;
  const overflowIds = useMemo(() => {
    const ids = new Set<string>();
    if (!document?.dialogues?.length) return ids;
    const bubbleById = new Map(document.bubbles.map(b => [b.id, b]));
    for (const rawDlg of document.dialogues) {
      const d = typographyLive.drafts[rawDlg.id] ?? rawDlg;
      if (!d.visible || !d.text.trim()) continue;
      const layer = typographyLive.layers[d.id];
      let overflowing: boolean;
      if (layer) {
        overflowing = Boolean(layer.overflow);
      } else {
        const parentBubble = d.bubble_id && d.auto_fit ? bubbleById.get(d.bubble_id) : undefined;
        const boxW = parentBubble ? parentBubble.rect[2] : d.width;
        const boxH = parentBubble ? parentBubble.rect[3] : d.height;
        overflowing = evaluateDialogueOverflow(d, boxW, boxH).isOverflowing;
      }
      if (overflowing) {
        if (d.bubble_id) ids.add(d.bubble_id);
        if (d.source_region_id) ids.add(d.source_region_id);
        ids.add(d.id);
      }
    }
    return ids;
  }, [document, typographyLive.drafts, typographyLive.layers, typographyLive.loading]);

  const activeOrderIds = useMemo(() => {
    if (!document) return [] as string[];
    if (detectionMode === 'text') {
      const visibleSet = new Set(
        document.textRegions
          .filter(r => r.origin === 'automatic_text_detection' || r.origin === 'manual')
          .map(r => r.id),
      );
      const ordered = (document.readingOrder ?? []).filter(id => visibleSet.has(id));
      for (const id of visibleSet) if (!ordered.includes(id)) ordered.push(id);
      return ordered.length ? ordered : document.textRegions.map(r => r.id);
    }
    return document.bubbles.filter(b => !b.excluded).map(b => b.id);
  }, [document, detectionMode]);

  const readingOrderMap = useMemo(() => {
    const map: Record<string, number> = {};
    const order = cachedPreview?.readingOrder ?? document?.readingOrder ?? [];
    order.forEach((id, idx) => { map[id] = idx + 1; });
    return map;
  }, [cachedPreview?.readingOrder, document?.readingOrder]);

  const reorderOrderMap = useMemo(() => {
    const map: Record<string, number> = {};
    reorderQueue.forEach((id, idx) => { map[id] = idx + 1; });
    return map;
  }, [reorderQueue]);

  useEffect(() => {
    setReorderMode(false);
    setReorderQueue([]);
  }, [document?.pageId, detectionMode]);

  const selectedBoxBounds = useMemo<[number, number] | null>(() => {
    if (!activeDialogue || !document) return null;
    const liveSelected = typographyLive.drafts[activeDialogue.id] ?? activeDialogue;
    const bubble = liveSelected.bubble_id && liveSelected.auto_fit
      ? document.bubbles.find(b => b.id === liveSelected.bubble_id)
      : undefined;
    if (bubble) return [bubble.rect[2], bubble.rect[3]];
    return [liveSelected.width, liveSelected.height];
  }, [activeDialogue, document, typographyLive.drafts]);

  const canMergeBoxes = detectionMode === 'text' ? selectedTextIds.size >= 2 : selected.size >= 2;
  const canSplitBox = detectionMode === 'text' ? (selectedTextIds.size === 1 || (selectedTextIds.size === 0 && Boolean(activeTextId))) : selected.size === 1;

  const commitReorder = async (queue: string[]) => {
    setReorderMode(false);
    setReorderQueue([]);
    if (!api || !document || queue.length === 0) return;
    await action(async () => {
      await flushEdits();
      if (detectionMode === 'text') {
        const allIds = document.readingOrder?.length ? document.readingOrder : document.textRegions.map(r => r.id);
        const remaining = allIds.filter(id => !queue.includes(id));
        const next = await api.post<State>('/v1/reading-order', { ids: [...queue, ...remaining] });
        setState(next);
      } else {
        const allIds = document.bubbles.map(b => b.id);
        const remaining = allIds.filter(id => !queue.includes(id));
        const next = await api.post<State>('/v1/bubbles/reorder', { pageId: document.pageId, ids: [...queue, ...remaining] });
        setState(next);
      }
      setSaveNotice('Reading order updated.');
    });
  };

  const finishReorderMode = async () => { await commitReorder(reorderQueue); };

  const toggleReorderMode = async () => {
    if (reorderMode) { await finishReorderMode(); return; }
    if (!document || !activeOrderIds.length) return;
    setTool('select');
    setReorderQueue([]);
    setReorderMode(true);
  };

  const handleReorderClick = (id: string) => {
    const existingIdx = reorderQueue.indexOf(id);
    if (existingIdx >= 0) {
      setReorderQueue(reorderQueue.slice(0, existingIdx));
      return;
    }
    const nextQueue = [...reorderQueue, id];
    if (activeOrderIds.length > 0 && nextQueue.length >= activeOrderIds.length) {
      void commitReorder(nextQueue);
    } else {
      setReorderQueue(nextQueue);
    }
  };

  const sortRtlNow = async () => {
    if (!api || !document) return;
    setReorderMode(false);
    setReorderQueue([]);
    await action(async () => {
      await flushEdits();
      const route = detectionMode === 'text' ? '/v1/text-regions/sort-rtl' : '/v1/bubbles/sort-rtl';
      const next = await api.post<State>(route, { pageId: document.pageId });
      setState(next);
      setSaveNotice('Bounding boxes sorted into Manga RTL reading order.');
    });
  };

  const mergeSelectedBoxes = async () => {
    if (!api || !document) return;
    const ids = detectionMode === 'text' ? [...selectedTextIds] : [...selected];
    if (ids.length < 2) return;
    await action(async () => {
      await flushEdits();
      const route = detectionMode === 'text' ? '/v1/text-regions/merge' : '/v1/bubbles/merge';
      const res = await api.post<State & { mergedId: string }>(route, { pageId: document.pageId, ids });
      setState(res);
      if (detectionMode === 'text') {
        setSelectedTextIds(new Set([res.mergedId]));
        setActiveTextId(res.mergedId);
        const linkedDlg = res.document?.dialogues.find(d => d.source_region_id === res.mergedId);
        setSelectedDialogueId(linkedDlg?.id ?? null);
        typography.select(linkedDlg?.id ?? null);
      } else {
        setSelected(new Set([res.mergedId]));
        const region = res.document?.textRegions.find(r => r.bubbleId === res.mergedId);
        setActiveTextId(region?.id ?? null);
        setSelectedTextIds(region ? new Set([region.id]) : new Set());
        const linkedDlg = res.document?.dialogues.find(d => d.bubble_id === res.mergedId || (region && d.source_region_id === region.id));
        setSelectedDialogueId(linkedDlg?.id ?? null);
        typography.select(linkedDlg?.id ?? null);
      }
      setSaveNotice('Merged selected boxes cleanly.');
    });
  };

  const splitSelectedBox = async () => {
    if (!api || !document) return;
    const targetId = detectionMode === 'text'
      ? (selectedTextIds.size === 1 ? [...selectedTextIds][0] : activeTextId)
      : (selected.size === 1 ? [...selected][0] : null);
    if (!targetId) return;
    await action(async () => {
      await flushEdits();
      const route = detectionMode === 'text' ? '/v1/text-regions/split' : '/v1/bubbles/split';
      const res = await api.post<State & { splitIds: string[]; focusId: string }>(route, { pageId: document.pageId, id: targetId });
      setState(res);
      const focusId = res.focusId || res.splitIds?.[1] || res.splitIds?.[0];
      if (focusId) {
        if (detectionMode === 'text') {
          setSelectedTextIds(new Set([focusId]));
          setActiveTextId(focusId);
          setActiveLayer('source');
          const linkedDlg = res.document?.dialogues.find(d => d.source_region_id === focusId);
          setSelectedDialogueId(linkedDlg?.id ?? null);
          typography.select(linkedDlg?.id ?? null);
        } else {
          setSelected(new Set([focusId]));
          setActiveLayer('bubble');
          const region = res.document?.textRegions.find(r => r.bubbleId === focusId);
          setActiveTextId(region?.id ?? null);
          setSelectedTextIds(region ? new Set([region.id]) : new Set());
          const linkedDlg = res.document?.dialogues.find(d => d.bubble_id === focusId || (region && d.source_region_id === region.id));
          setSelectedDialogueId(linkedDlg?.id ?? null);
          typography.select(linkedDlg?.id ?? null);
        }
        setRightCollapsed(false);
        requestAnimationFrame(() => window.document.getElementById('typography-text')?.focus());
      }
      setSaveNotice('Split bounding box into two regions.');
    });
  };

  const autoFitActiveDialogue = async () => {
    if (!api || !document) return;
    if (!activeDialogue) {
      setSaveNotice('Select or type dialogue text first to Auto-Fit inside the bubble.');
      return;
    }
    setExpandBusy(true);
    try {
      const message = await typography.fitInsideBubble(activeDialogue.id);
      if (message) setSaveNotice(message);
    } catch (reason) {
      reportError(reason);
    } finally {
      setExpandBusy(false);
    }
  };

  const expandSelectedBox = async () => {
    if (!api || !document) return;
    const bubbleTarget = activeDialogue?.bubble_id ?? (detectionMode === 'bubble' && selected.size === 1 ? [...selected][0] : null);
    const regionTarget = activeDialogue?.source_region_id ?? (activeText?.id ?? null);
    if (!bubbleTarget && !regionTarget) return;
    setExpandBusy(true);
    try {
      await action(async () => {
        await flushEdits();
        const route = bubbleTarget ? `/v1/bubbles/${bubbleTarget}/expand` : `/v1/text-regions/${regionTarget}/expand`;
        const next = await api.post<State>(route, { pageId: document.pageId, paddingRatio: 0.15 });
        setState(next);
        setSaveNotice('Expanded bounding box by 15%.');
      });
    } finally {
      setExpandBusy(false);
    }
  };

  qolActionsRef.current = {
    reorderMode,
    canMerge: canMergeBoxes,
    canSplit: canSplitBox,
    toggleReorderMode,
    finishReorderMode,
    mergeSelectedBoxes,
    splitSelectedBox,
  };

  const qolContextValue = {
    reorderMode,
    reorderOrder: reorderOrderMap,
    reorderNextNumber: reorderQueue.length + 1,
    reorderTotal: activeOrderIds.length,
    readingOrderMap,
    onReorderClick: handleReorderClick,
    onFinishReorder: () => { void finishReorderMode(); },
    overflowIds,
    selectedTextIds,
    onTextMultiSelect: selectTextMulti,
  };

  const currentTextNumber = activeText && document ? Math.max(1, document.textRegions.indexOf(activeText) + 1) : null;
  const activeBadgeLabel = active && currentBubbleNumber !== null
    ? `#${String(currentBubbleNumber).padStart(2, '0')}`
    : currentTextNumber !== null
      ? `#${String(currentTextNumber).padStart(2, '0')}`
      : activeDialogue && document
        ? `#${String(Math.max(1, document.dialogues.findIndex(d => d.id === activeDialogue.id) + 1)).padStart(2, '0')}`
        : '—';

  const applyTypographyPreset = (slot: 1 | 2 | 3 | 4 | 5) => {
    setActivePresetSlot(slot);
    const preset = TYPOGRAPHY_PRESETS.find(p => p.slot === slot);
    if (!preset || !activeDialogue) return;
    const base = typographyLive.drafts[activeDialogue.id] ?? activeDialogue;
    typography.edit(activeDialogue.id, {
      ...preset.patch,
      style: { ...base.style, ...preset.style },
    });
    void typography.flush().catch(() => {});
  };

  const overflowEntries = useMemo(() => {
    if (!document?.dialogues?.length) return [] as Array<{ id: string; label: string; dialogue: Dialogue }>;
    const list: Array<{ id: string; label: string; dialogue: Dialogue }> = [];
    document.dialogues.forEach((d, idx) => {
      const hit = overflowIds.has(d.id) || (d.bubble_id && overflowIds.has(d.bubble_id)) || (d.source_region_id && overflowIds.has(d.source_region_id));
      if (!hit) return;
      const bIdx = d.bubble_id ? document.bubbles.findIndex(b => b.id === d.bubble_id) : -1;
      const num = bIdx >= 0 ? bIdx + 1 : idx + 1;
      list.push({ id: d.id, label: `#${String(num).padStart(2, '0')}`, dialogue: d });
    });
    return list;
  }, [document, overflowIds]);

  const jumpToOverflowEntry = (entry: { id: string; label: string; dialogue: Dialogue }) => {
    if (!document) return;
    if (stage === 'qa' || stage === 'clean') handleStageChange('typeset');
    selectDialogue(entry.dialogue.id);
    setShowTypography(true);
    setShowSelection(true);
    viewport.update({
      pan: {
        x: entry.dialogue.x + entry.dialogue.width / 2 - document.width / 2,
        y: entry.dialogue.y + entry.dialogue.height / 2 - document.height / 2,
      },
    });
    requestAnimationFrame(() => window.document.getElementById('typography-text')?.focus());
  };

  const jumpToQaIssue = (issue: QaOverflowIssue) => {
    if (!document) return;
    if (stage === 'qa' || stage === 'clean') handleStageChange('typeset');
    if (issue.pageId !== document.pageId && state.chapter) {
      pendingQaJumpRef.current = { pageId: issue.pageId, dialogueId: issue.dialogueId };
      switchPage(issue.pageId);
      return;
    }
    const target = document.dialogues.find(d => d.id === issue.dialogueId);
    if (target) {
      jumpToOverflowEntry({ id: target.id, label: issue.label, dialogue: target });
    }
  };

  const jumpToNextOverflow = () => {
    if (overflowEntries.length > 0) {
      const curIdx = activeDialogue ? overflowEntries.findIndex(e => e.id === activeDialogue.id) : -1;
      const next = overflowEntries[(curIdx + 1) % overflowEntries.length];
      if (next) {
        jumpToOverflowEntry(next);
        return;
      }
    }
    if (qaReport && qaReport.issues.length > 0) {
      jumpToQaIssue(qaReport.issues[0]);
    }
  };

  const handleStageChange = (next: WorkspaceStage) => {
    setStage(next);
    if (next === 'clean') {
      setPcdStage('cleaned');
      viewport.update({ mode: 'onion', peek: false });
    } else if (next === 'translate' || next === 'typeset') {
      setPcdStage('final');
      const preferSplit = typeof window === 'undefined' || window.innerWidth >= 1280;
      viewport.update({ mode: preferSplit ? 'dual' : 'single', peek: false });
      if (tool.startsWith('heal-') || tool.startsWith('mask-')) setTool('select');
    }
  };

  const pageStats = useMemo<Record<string, PageRailStat>>(() => {
    const map: Record<string, PageRailStat> = {};
    const chapterPages = state.chapter?.pages ?? [];
    const qaByPage = new Map((qaReport?.pages ?? []).map(q => [q.pageId, q]));
    for (const p of chapterPages) {
      const isActivePage = document && p.id === document.pageId;
      const qaPage = qaByPage.get(p.id);
      if (isActivePage) {
        const activeBubbles = document.bubbles.filter(b => !b.excluded);
        const total = activeBubbles.length || document.textRegions.length || document.dialogues.length;
        const approvedSet = approvedMap[p.id];
        const translatedCount = document.dialogues.filter(d => d.text.trim().length > 0).length;
        const done = Math.min(total, Math.max(approvedSet?.size ?? 0, translatedCount));
        const cleaned = Boolean(p.cleaned) || activeBubbles.some(b => b.cleaning === 'Cleaned');
        const errors = Math.max(overflowEntries.length, qaPage && qaPage.revision === document.revision ? qaPage.overflowCount : 0);
        map[p.id] = { total, done, errors, cleaned };
      } else {
        const total = qaPage ? Math.max(p.bubbles, qaPage.totalBubbles) : p.bubbles;
        const approvedCount = approvedMap[p.id]?.size ?? 0;
        const done = qaPage
          ? Math.max(qaPage.translatedCount, approvedCount)
          : (p.translated ? Math.max(total, approvedCount) : approvedCount);
        map[p.id] = {
          total,
          done,
          errors: qaPage?.overflowCount ?? 0,
          cleaned: Boolean(p.cleaned) || total > 0,
        };
      }
    }
    return map;
  }, [state.chapter?.pages, document, approvedMap, overflowEntries.length, qaReport]);

  const chapterChip = useMemo(() => {
    if (!document) return null;
    if (stage === 'clean') {
      const bubbles = document.bubbles.filter(b => !b.excluded);
      const total = bubbles.length;
      const cleanedCount = bubbles.filter(b => b.cleaning === 'Cleaned').length;
      if (total === 0) return { variant: 'warn' as const, label: '0 bubbles detected', title: 'Press D to auto-clean page' };
      return {
        variant: cleanedCount >= total ? ('ok' as const) : ('warn' as const),
        label: `${cleanedCount}/${total} cleaned`,
        title: 'Bubbles cleaned on active page',
      };
    }
    if (stage === 'qa' && state.chapter?.pages?.length) {
      const allPagesList = state.chapter.pages;
      let totalErrors = 0;
      let readyPages = 0;
      for (const p of allPagesList) {
        const st = pageStats[p.id];
        if (st?.errors) totalErrors += st.errors;
        else if (st && ((st.total > 0 && st.done >= st.total) || (p.translated && st.total === 0))) readyPages += 1;
      }
      if (totalErrors > 0) {
        return { variant: 'err' as const, label: `${totalErrors} ${totalErrors === 1 ? 'error' : 'errors'}`, onClick: jumpToNextOverflow };
      }
      return {
        variant: readyPages >= allPagesList.length ? ('ok' as const) : ('warn' as const),
        label: `${readyPages}/${allPagesList.length} pages ready`,
      };
    }
    const activeStat = pageStats[document.pageId];
    const total = activeStat?.total ?? document.bubbles.filter(b => !b.excluded).length;
    const done = activeStat?.done ?? 0;
    if (overflowEntries.length > 0) {
      return {
        variant: 'err' as const,
        label: `${done}/${total} · ${overflowEntries.length} overflow`,
        title: 'Click to jump to overflowing bubble',
        onClick: jumpToNextOverflow,
      };
    }
    return {
      variant: total > 0 && done >= total ? ('ok' as const) : ('warn' as const),
      label: `${done}/${total} approved`,
    };
  }, [document, stage, state.chapter?.pages, pageStats, overflowEntries.length]);

  const bubbleHeaderNode = (
    <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 4 }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: 2 }} role="group" aria-label="Box actions">
        <button
          type="button"
          className="hf-icon-btn"
          style={{ width: 28, height: 28, minWidth: 28, minHeight: 28 }}
          disabled={!api || busy || running || activeOrderIds.length < 2}
          onClick={() => void sortRtlNow()}
          title="Sort RTL"
          aria-label="Sort RTL"
        >
          <ArrowRightLeft size={14} strokeWidth={1.5} />
        </button>
        <button
          type="button"
          className={`hf-icon-btn ${reorderMode ? 'is-active' : ''}`}
          style={{ width: 28, height: 28, minWidth: 28, minHeight: 28 }}
          aria-pressed={reorderMode}
          disabled={!api || busy || running || activeOrderIds.length === 0}
          onClick={() => void toggleReorderMode()}
          title="Reorder Bubbles (O)"
          aria-label="Reorder Bubbles (O)"
        >
          <ListOrdered size={14} strokeWidth={1.5} />
        </button>
        <button
          type="button"
          className="hf-icon-btn"
          style={{ width: 28, height: 28, minWidth: 28, minHeight: 28 }}
          disabled={!api || busy || running || !canMergeBoxes}
          onClick={() => void mergeSelectedBoxes()}
          title="Merge Selected (M)"
          aria-label="Merge Selected (M)"
        >
          <Combine size={14} strokeWidth={1.5} />
        </button>
        <button
          type="button"
          className="hf-icon-btn"
          style={{ width: 28, height: 28, minWidth: 28, minHeight: 28 }}
          disabled={!api || busy || running || !canSplitBox}
          onClick={() => void splitSelectedBox()}
          title="Split Bubble (S)"
          aria-label="Split Bubble (S)"
        >
          <SplitSquareHorizontal size={14} strokeWidth={1.5} />
        </button>
        <button
          type="button"
          className="hf-icon-btn"
          style={{ width: 28, height: 28, minWidth: 28, minHeight: 28 }}
          disabled={!api || !document || busy || running}
          onClick={() => createDialogue()}
          title="New Text Box"
          aria-label="New Box"
        >
          <Plus size={14} strokeWidth={1.5} />
        </button>
      </div>
      <button
        type="button"
        className="hf-icon-btn"
        style={{ width: 28, height: 28, minWidth: 28, minHeight: 28, color: 'var(--status-error)' }}
        disabled={!api || busy || running || !(active || activeText || activeDialogue)}
        onClick={() => {
          if (activeDialogue && !active && !activeText) deleteDialogue(activeDialogue.id);
          else if (activeText && (detectionMode === 'text' || !active)) deleteTextRegion(activeText.id);
          else if (active) deleteActiveBubble();
          else if (activeText) deleteTextRegion(activeText.id);
          else if (activeDialogue) deleteDialogue(activeDialogue.id);
        }}
        title="Delete Box (Del)"
        aria-label="Delete Box (Del)"
      >
        <Trash2 size={14} strokeWidth={1.5} />
      </button>
    </div>
  );

  const parsedResizeW = Math.round(Number(resizeWidth));
  const parsedResizeH = Math.round(Number(resizeHeight));
  const resizeValid = Number.isFinite(parsedResizeW) && Number.isFinite(parsedResizeH) && parsedResizeW >= 64 && parsedResizeH >= 64 && parsedResizeW <= 12000 && parsedResizeH <= 12000;
  const resizeDirty = Boolean(document && (parsedResizeW !== document.width || parsedResizeH !== document.height));
  const resizeScopeAll = Boolean(detectAll && (state.chapter?.pages.length ?? 1) > 1);
  const applyPageResize = () => {
    if (!api || !document || busy || running || !resizeValid) return;
    const scope = resizeScopeAll ? 'chapter' : 'page';
    void action(async () => {
      await flushEdits();
      const next = await api.post<State>('/v1/page/resize', { width: parsedResizeW, height: parsedResizeH, scope });
      frames.clearCache();
      await refresh(api, true, next, () => viewport.reset());
      setSaveNotice(`Resized ${scope === 'chapter' ? 'all pages' : 'page'} to ${parsedResizeW} × ${parsedResizeH}px.`);
    }, `Resizing ${scope === 'chapter' ? 'all pages' : 'page'}…`);
  };

  const applyHealingRemove = () => {
    if (!api || !document || busy || running) return;
    if (!healingStrokes.some(s => s.mode === 'add')) {
      if (selectedLassoInfo) {
        cleanLassoBubbles([selectedLassoInfo.id]);
        return;
      }
      if (uncleanedLassoBubbles.length > 0) {
        cleanLassoBubbles(uncleanedLassoBubbles.map(b => b.id));
        return;
      }
      if (canCleanSelected) clean();
      return;
    }
    const progressLabel =
      healEngineMode === 'local'
        ? 'Local LaMa Inpainting…'
        : healEngineMode === 'ai'
          ? 'Gemini AI Lineart Inpainting…'
          : 'Smart Inpainting (Local LaMa / AI)…';
    void action(async () => {
      await flushEdits();
      const healed = await api.post<{ state: State; result: { method: string; reason?: string; changedPixels: number } }>('/v1/healing/roi', {
        pageId: document.pageId,
        strokes: healingStrokes.map(s => ({
          points: s.points.map(p => [Math.round(p.x), Math.round(p.y)]),
          radius: s.radius,
          mode: s.mode,
        })),
        radius: brushRadius,
        dilation: healingDilation,
        autoWhiteHalo,
        contextPadding: healingContextPadding,
        method,
        engine: healEngineMode,
      });
      setHealingStrokes([]);
      await refresh(api, true);
      setSaveNotice(healed.result?.reason || `Removed via ${healed.result?.method || 'Local LaMa ONNX'}.`);
    }, progressLabel);
  };

  const commitBubbleRect = async (id: string, rect: RegionRect) => {
    if (!api || busy || running) throw new Error('Wait until the editor is ready.');
    setBusy(true); setPreview(null); setMaskUrl(null);
    try { setState(await api.post<State>(`/v1/bubbles/${encodeURIComponent(id)}/geometry`, { rect })); }
    catch (reason) { reportError(reason); throw reason; }
    finally { setBusy(false); }
  };
  const commitRegionRect = async (id: string, rect: RegionRect) => {
    if (!api || busy || running) throw new Error('Wait until the local engine is ready.');
    setBusy(true); setError(''); setSaveNotice('');
    try { setState(await api.post<State>(`/v1/text-regions/${encodeURIComponent(id)}`, { rect })); }
    catch (reason) { reportError(reason); throw reason; }
    finally { setBusy(false); }
  };
  const editTextRegion = (region: TextRegion) => { if (!busy && !running) { selectTextRegion(region.id); setTextEditorError(''); setTextEditor(sessionForRegion(region)); } };
  const saveEditorText = async (value: string) => {
    if (!api || !textEditor || busy || running) return;
    setBusy(true); setError(''); setSaveNotice(''); setTextEditorError('');
    try {
      const previousIds = new Set(document?.textRegions.map(region => region.id));
      const next = textEditor.id ? await api.post<State>(`/v1/text-regions/${encodeURIComponent(textEditor.id)}`, { text: value }) : await api.post<State>('/v1/text-regions', { rect: textEditor.rect, text: value, bubbleId: null });
      setState(next); setTextEditor(null); setTool('select'); setManualRect(null);
      const id = textEditor.id ?? next.document?.textRegions.find(region => !previousIds.has(region.id))?.id ?? null;
      setActiveTextId(id); setRightCollapsed(false);
    } catch (reason) { reportError(reason); setTextEditorError(reason instanceof Error ? reason.message : String(reason)); }
    finally { setBusy(false); }
  };
  const preparePreview = () => { if (api && canPreview) void action(async () => {
    setRightCollapsed(false);
    await flushEdits();
    const result = await requestSelectionPreview(api);
    const url = await api.image('preview-overlay');
    setPreview(result); setMaskUrl(url); setShowMask(true);
  }); };

  const activeJob = jobActive ? state.job : null;
  const operationMessage = activeJob?.message || operation;
  const pages = state.chapter?.pages;
  const pageCount = pages?.length ?? 1;
  const pageIndex = pages?.findIndex(page => page.id === (pendingPageId ?? state.chapter?.activePageId)) ?? 0;
  const canNavigate = Boolean(api) && !jobActive && (!busy || navigation.running);
  const goToAdjacentPage = (offset: number) => {
    const page = pages?.[pageIndex + offset];
    return page && canNavigate ? () => switchPage(page.id) : undefined;
  };

  const zenHidden = zenCollapse && isPaintingStroke;

  const manualLassoBubbles = useMemo(
    () => (document?.bubbles ?? []).filter(b => Boolean(b.manualRegion)),
    [document?.bubbles],
  );
  const uncleanedLassoBubbles = useMemo(
    () => manualLassoBubbles.filter(b => !b.hasAppliedMask && b.cleaning !== 'Cleaned'),
    [manualLassoBubbles],
  );
  const activeManualBubble = useMemo(() => {
    if (!document) return null;
    if (active?.manualRegion) return active;
    if (activeText?.bubbleId) {
      const linked = document.bubbles.find(b => b.id === activeText.bubbleId);
      if (linked?.manualRegion) return linked;
    }
    return null;
  }, [document, active, activeText]);
  const selectedLassoInfo = useMemo(() => {
    if (!document || !activeManualBubble) return null;
    const idx = document.bubbles.findIndex(b => b.id === activeManualBubble.id);
    return {
      id: activeManualBubble.id,
      number: idx >= 0 ? idx + 1 : document.bubbles.length,
      cleaned: Boolean(activeManualBubble.hasAppliedMask || activeManualBubble.cleaning === 'Cleaned'),
    };
  }, [document, activeManualBubble]);

  const verticalToolDockNode = (stage === 'clean' || stage === 'typeset') && document ? (
    <nav className="yw-tool-rail" aria-label={stage === 'clean' ? 'Alat Clean & Inpaint' : 'Alat sentuh cepat Typeset'} onPointerDown={e => e.stopPropagation()}>
      <button
        type="button"
        className={`yw-tool-btn ${tool === 'select' ? 'is-active' : ''}`}
        aria-label="Select (V)"
        aria-pressed={tool === 'select'}
        title="Select · V"
        disabled={!api || busy || running}
        onClick={() => activateTool('select')}
      >
        <MousePointer2 size={17} strokeWidth={1.65} />
      </button>

      <div className="yw-tool-rail-sep" role="separator" />

      <button
        type="button"
        className={`yw-tool-btn ${tool === 'heal-touchup' ? 'is-active' : ''}`}
        aria-label="Bubble-Safe Touch-Up Brush (W)"
        aria-pressed={tool === 'heal-touchup'}
        title="Bubble-Safe Touch-Up · W"
        disabled={!api || busy || running || Boolean(composition.artwork_locked)}
        onClick={() => activateTool(tool === 'heal-touchup' ? 'select' : 'heal-touchup')}
      >
        <Bandage size={17} strokeWidth={1.65} />
      </button>
      <button
        type="button"
        className={`yw-tool-btn ${tool === 'heal-restore' ? 'is-active' : ''}`}
        aria-label="Restore Original Brush"
        aria-pressed={tool === 'heal-restore'}
        title="Restore Original Brush"
        disabled={!api || busy || running || Boolean(composition.artwork_locked)}
        onClick={() => activateTool(tool === 'heal-restore' ? 'select' : 'heal-restore')}
      >
        <RotateCcw size={17} strokeWidth={1.65} />
      </button>
      {stage === 'clean' && (
        <>
          <button
            type="button"
            className={`yw-tool-btn ${tool === 'heal-brush' && healBrushMode === 'add' ? 'is-active' : ''}`}
            aria-label="Spot Brush (B)"
            aria-pressed={tool === 'heal-brush' && healBrushMode === 'add'}
            title="Spot Brush · B"
            disabled={!api || busy || running}
            onClick={() => { setHealBrushMode('add'); activateTool('heal-brush'); }}
          >
            <Paintbrush size={17} strokeWidth={1.65} />
          </button>
          <button
            type="button"
            className={`yw-tool-btn ${tool === 'heal-brush' && healBrushMode === 'erase' ? 'is-active' : ''}`}
            aria-label="Eraser (E)"
            aria-pressed={tool === 'heal-brush' && healBrushMode === 'erase'}
            title="Eraser · E"
            disabled={!api || busy || running}
            onClick={() => { setHealBrushMode('erase'); activateTool('heal-brush'); }}
          >
            <Eraser size={17} strokeWidth={1.65} />
          </button>

          <div className="yw-tool-rail-sep" role="separator" />

          <button
            type="button"
            className={`yw-tool-btn ${tool === 'manual' ? 'is-active' : ''}`}
            aria-label="Kotak Lasso Manual (L)"
            aria-pressed={tool === 'manual'}
            title="Kotak Lasso Manual · L"
            disabled={!api || busy || running}
            onClick={() => activateTool(tool === 'manual' ? 'select' : 'manual')}
          >
            <Lasso size={17} strokeWidth={1.65} />
          </button>
          <button
            type="button"
            className="yw-tool-btn"
            aria-label={detectAll && pageCount > 1 ? 'Auto-Clean Semua Halaman (D)' : 'Auto-Clean Halaman (D)'}
            title={detectAll && pageCount > 1 ? 'Auto-Clean Semua Halaman · D' : 'Auto-Clean Halaman · D'}
            disabled={!canScan}
            onClick={() => scan()}
          >
            <Scan size={17} strokeWidth={1.65} />
          </button>
          <button
            type="button"
            className="yw-tool-btn"
            aria-label="Magic Heal / Hapus Lasso (H)"
            title="Magic Heal / Hapus Isi Lasso · H"
            disabled={!api || busy || running || (!healingStrokes.some(s => s.mode === 'add') && !canCleanSelected && !selectedLassoInfo && uncleanedLassoBubbles.length === 0)}
            onClick={applyHealingRemove}
          >
            <Wand2 size={17} strokeWidth={1.65} />
          </button>
        </>
      )}
    </nav>
  ) : null;

  const liveActiveDialogue = activeDialogue ? (typographyLive.drafts[activeDialogue.id] ?? activeDialogue) : null;
  const activeSelectionId = active?.id ?? activeText?.id ?? activeDialogue?.id ?? null;
  const activeSelectionOverflow = Boolean(
    (active && overflowIds.has(active.id)) ||
      (activeText && overflowIds.has(activeText.id)) ||
      (activeDialogue && overflowIds.has(activeDialogue.id)),
  );
  const activeSelectionApproved = Boolean(activeSelectionId && approvedBubbles.has(activeSelectionId));

  const onCanvasHudNode =
    document && stage === 'clean' && !isPaintingStroke && tool !== 'heal-touchup' && tool !== 'heal-restore' && (selectedLassoInfo || uncleanedLassoBubbles.length > 0) ? (
      <div
        className="hf-lasso-pill"
        role="toolbar"
        aria-label="Lasso manual box actions"
        onPointerDown={e => e.stopPropagation()}
      >
        <span className={`hf-lasso-pill-dot ${selectedLassoInfo?.cleaned ? 'is-cleaned' : ''}`} aria-hidden="true" />
        <span className="hf-lasso-pill-label">
          {selectedLassoInfo
            ? `Lasso #${String(selectedLassoInfo.number).padStart(2, '0')}`
            : `${uncleanedLassoBubbles.length} Kotak Lasso`}
        </span>
        <span className="hf-lasso-pill-meta">
          {selectedLassoInfo
            ? (selectedLassoInfo.cleaned ? 'Bersih' : 'Atur handle lalu hapus')
            : 'Siap dihapus'}
        </span>
        <button
          type="button"
          className="hf-btn hf-btn-primary"
          style={{ height: 28, minHeight: 28, padding: '0 10px', fontSize: 12, borderRadius: 999 }}
          disabled={!api || busy || running || Boolean(composition.artwork_locked)}
          onClick={() => {
            if (selectedLassoInfo) cleanLassoBubbles([selectedLassoInfo.id]);
            else cleanLassoBubbles(uncleanedLassoBubbles.map(b => b.id));
          }}
          title={selectedLassoInfo ? 'Hapus teks/isi kotak Lasso ini (H)' : 'Hapus isi semua kotak Lasso (H)'}
        >
          <Sparkles size={13} strokeWidth={1.75} aria-hidden="true" />
          <span>
            {selectedLassoInfo
              ? (selectedLassoInfo.cleaned ? 'Hapus Ulang' : 'Hapus Lasso')
              : `Hapus Semua (${uncleanedLassoBubbles.length})`}
          </span>
        </button>
        {selectedLassoInfo && uncleanedLassoBubbles.length > 1 && (
          <button
            type="button"
            className="hf-btn hf-btn-secondary"
            style={{ height: 28, minHeight: 28, padding: '0 9px', fontSize: 11.5, borderRadius: 999 }}
            disabled={!api || busy || running || Boolean(composition.artwork_locked)}
            onClick={() => cleanLassoBubbles(uncleanedLassoBubbles.map(b => b.id))}
            title="Hapus semua kotak Lasso yang belum dibersihkan sekaligus"
          >
            <span>Semua ({uncleanedLassoBubbles.length})</span>
          </button>
        )}
        <button
          type="button"
          className="hf-icon-btn"
          style={{ width: 28, height: 28, minHeight: 28, borderRadius: 999 }}
          disabled={!api || busy || running}
          onClick={() => activateTool('manual')}
          aria-label="Tambah kotak Lasso baru (L)"
          title="Gambar kotak Lasso baru (L)"
        >
          <Plus size={14} strokeWidth={1.75} aria-hidden="true" />
        </button>
        {selectedLassoInfo && (
          <button
            type="button"
            className="hf-icon-btn"
            style={{ width: 28, height: 28, minHeight: 28, borderRadius: 999 }}
            disabled={!api || busy || running}
            onClick={() => removeLassoBubble(selectedLassoInfo.id)}
            aria-label="Hapus kotak Lasso"
            title={selectedLassoInfo.cleaned ? 'Hapus kotak & kembalikan piksel asli' : 'Batalkan & hapus penanda kotak Lasso'}
          >
            <Trash2 size={14} strokeWidth={1.6} aria-hidden="true" />
          </button>
        )}
      </div>
    ) : document && (stage === 'typeset' || stage === 'translate') && tool !== 'heal-touchup' && tool !== 'heal-restore' && (active || activeText || activeDialogue || manualRect) ? (
      <OnCanvasHud
        badgeLabel={activeBadgeLabel}
        sourceText={activeText ? manualDraft : text}
        onSourceChange={(activeText || active) ? val => {
          unapproveActiveBubble();
          if (activeText) setManualDraft(val);
          else setText(val);
        } : undefined}
        onSourceFocus={() => { sourceFocused.current = true; }}
        onSourceBlur={() => { sourceFocused.current = false; saveSource(); }}
        dialogue={activeDialogue}
        liveDialogue={liveActiveDialogue}
        liveLayer={activeDialogue ? typographyLive.layers[activeDialogue.id] ?? null : null}
        session={typography}
        boxBounds={selectedBoxBounds}
        isApproved={activeSelectionApproved}
        isOverflow={activeSelectionOverflow}
        disabled={!api || busy || running || regionGesture}
        canPolish={Boolean(api && document && (active || activeText) && !pendingPageId)}
        polishBusy={translateBusy}
        expandBusy={expandBusy}
        canDraftEmpty={Boolean((selected.size === 1 || activeText || manualRect) && !activeDialogue && api)}
        draftAnchorKey={active?.id ?? activeText?.id ?? (manualRect ? manualRect.join(',') : null)}
        onEnsureDialogue={ensureDialogueForSelection}
        onPolish={() => translate(active ? 'bubble' : 'text')}
        onAutoFit={() => void autoFitActiveDialogue()}
        onApprove={approveAndAdvance}
        onTextEdited={unapproveActiveBubble}
      />
    ) : null;

  const paletteCommands = useMemo<PaletteCommand[]>(() => {
    const cmds: PaletteCommand[] = [
      {
        id: 'auto-clean-page',
        group: 'Pipeline',
        title: 'Auto-Clean Page',
        keywords: 'detect scan inpaint lama',
        shortcut: 'D',
        icon: <Scan size={16} strokeWidth={1.5} />,
        disabled: !canScan,
        run: () => { setActiveView('workspace'); handleStageChange('clean'); scan('current'); },
      },
      {
        id: 'auto-clean-all',
        group: 'Pipeline',
        title: 'Auto-Clean All Pages',
        keywords: 'batch scan chapter',
        shortcut: 'Ctrl+Shift+C',
        icon: <Sparkles size={16} strokeWidth={1.5} />,
        disabled: !canScan,
        run: () => { setActiveView('workspace'); scan('all'); },
      },
      {
        id: 'translate-run',
        group: 'Pipeline',
        title: detectAll && pageCount > 1 ? 'Translate Chapter' : 'Translate Page',
        keywords: 'ai ocr gemini openai',
        shortcut: 'Ctrl+Shift+T',
        icon: <Languages size={16} strokeWidth={1.5} />,
        disabled: !api || !document || Boolean(pendingPageId) || busy || jobActive,
        run: () => { setActiveView('workspace'); translate(detectAll && pageCount > 1 ? 'chapter' : 'page'); },
      },
      {
        id: 'export-studio',
        group: 'Pipeline',
        title: 'Open Export Studio',
        keywords: 'png jpeg cbz pdf psd krita ora',
        shortcut: 'Ctrl+E',
        icon: <Download size={16} strokeWidth={1.5} />,
        disabled: !document || busy || running,
        run: () => { void flushEdits().then(() => setExportOpen(true), reportError); },
      },
      {
        id: 'save-project',
        group: 'Pipeline',
        title: 'Save Project (.yui)',
        keywords: 'disk save',
        shortcut: 'Ctrl+S',
        icon: <Save size={16} strokeWidth={1.5} />,
        disabled: !document || busy || running,
        run: () => download('project'),
      },
      {
        id: 'save-yuipack',
        group: 'Pipeline',
        title: 'Simpan Semua Chapter (.yuipack)',
        keywords: 'disk save all chapter yuipack pack bundle',
        icon: <Save size={16} strokeWidth={1.5} />,
        disabled: !document || busy || running,
        run: () => exportChapterYuiPack(),
      },
      {
        id: 'open-files',
        group: 'Pipeline',
        title: 'Open Manga Files or Project',
        keywords: 'import cbz pdf image',
        shortcut: 'Ctrl+O',
        icon: <FolderOpen size={16} strokeWidth={1.5} />,
        disabled: busy || running,
        run: choose,
      },
      {
        id: 'stage-clean',
        group: 'View & Typography',
        title: 'Switch to Clean & Inpaint',
        keywords: 'curtain wipe spot brush',
        icon: <Paintbrush size={16} strokeWidth={1.5} />,
        disabled: !document,
        run: () => { setActiveView('workspace'); handleStageChange('clean'); },
      },
      {
        id: 'stage-translate',
        group: 'View & Typography',
        title: 'Switch to Translate',
        keywords: 'ocr script queue',
        icon: <Languages size={16} strokeWidth={1.5} />,
        disabled: !document,
        run: () => { setActiveView('workspace'); handleStageChange('translate'); },
      },
      {
        id: 'stage-typeset',
        group: 'View & Typography',
        title: 'Switch to Typeset',
        keywords: 'font style typography hud',
        icon: <Type size={16} strokeWidth={1.5} />,
        disabled: !document,
        run: () => { setActiveView('workspace'); handleStageChange('typeset'); },
      },
      {
        id: 'touchup-brush',
        group: 'View & Typography',
        title: 'Bubble-Safe Touch-Up Brush',
        keywords: 'erase manual ink clean touchup border safe',
        shortcut: 'W',
        icon: <Bandage size={16} strokeWidth={1.5} />,
        disabled: !api || !document || Boolean(composition.artwork_locked),
        run: () => { setActiveView('workspace'); activateTool('heal-touchup'); },
      },
      {
        id: 'expand-box-15',
        group: 'View & Typography',
        title: 'Expand Active Box (+15%)',
        keywords: 'enlarge bubble resize overflow margin',
        icon: <Plus size={16} strokeWidth={1.5} />,
        disabled: !api || !document || expandBusy || (!activeDialogue && selected.size !== 1 && !activeText),
        run: () => { void expandSelectedBox(); },
      },
      {
        id: 'stage-qa',
        group: 'View & Typography',
        title: 'Open QA Lightbox',
        keywords: 'grid overview review',
        icon: <LayoutGrid size={16} strokeWidth={1.5} />,
        disabled: !document,
        run: () => { setActiveView('workspace'); handleStageChange('qa'); },
      },
      {
        id: 'cycle-view',
        group: 'View & Typography',
        title: 'Cycle Canvas View (Split / Curtain / Focus)',
        shortcut: '\\',
        icon: <Eye size={16} strokeWidth={1.5} />,
        disabled: !document,
        run: () => viewport.cycleMode(),
      },
      {
        id: 'jump-overflow',
        group: 'View & Typography',
        title: overflowEntries.length ? `Jump to Next Overflow (${overflowEntries[0].label})` : 'Jump to Next Overflow',
        shortcut: 'Ctrl+Shift+N',
        icon: <AlertTriangle size={16} strokeWidth={1.5} />,
        disabled: overflowEntries.length === 0,
        run: jumpToNextOverflow,
      },
      {
        id: 'toggle-rail',
        group: 'View & Typography',
        title: leftCollapsed ? 'Show Page Rail' : 'Hide Page Rail',
        shortcut: 'Ctrl+B',
        icon: <PanelLeft size={16} strokeWidth={1.5} />,
        disabled: !document,
        run: () => setLeftCollapsed(v => !v),
      },
      {
        id: 'toggle-inspector',
        group: 'View & Typography',
        title: rightCollapsed ? 'Show Right Inspector' : 'Hide Right Inspector',
        shortcut: 'Ctrl+I',
        icon: <PanelRight size={16} strokeWidth={1.5} />,
        disabled: !document,
        run: () => setRightCollapsed(v => !v),
      },
      {
        id: 'open-settings',
        group: 'View & Typography',
        title: 'Open Settings & Engine Preferences',
        shortcut: 'Ctrl+,',
        icon: <Settings size={16} strokeWidth={1.5} aria-hidden="true" />,
        run: () => setSettings({ section: 'translation' }),
      },
    ];

    if (state.chapter?.pages?.length) {
      state.chapter.pages.forEach((p, idx) => {
        cmds.push({
          id: `page-${p.id}`,
          group: 'Pages',
          title: `Page ${String(idx + 1).padStart(2, '0')} · ${p.name}`,
          keywords: `go jump page ${idx + 1}`,
          icon: <FileText size={16} strokeWidth={1.5} />,
          disabled: !canNavigate,
          run: () => {
            setActiveView('workspace');
            if (stage === 'qa') handleStageChange('typeset');
            switchPage(p.id);
          },
        });
      });
    }
    return cmds;
  }, [api, busy, canNavigate, canScan, detectAll, document, jobActive, leftCollapsed, overflowEntries, pageCount, pendingPageId, rightCollapsed, running, stage, state.chapter?.pages]);

  const activeStatusContext = useMemo(() => {
    if (!document) return api ? 'Ready' : 'Disconnected';
    if (tool === 'heal-touchup') {
      return `Touch-Up · ${brushRadius} px${protectBubbleBorder ? ' · Border Safe' : ''} · Alt+Scroll size`;
    }
    if (tool === 'heal-restore') {
      return `Restore Original · ${brushRadius} px · Lukis untuk kembalikan piksel asli · Alt+Scroll size`;
    }
    if (stage === 'qa') return 'QA Lightbox';
    if (stage === 'clean') {
      if (tool === 'heal-brush') return `${healBrushMode === 'erase' ? 'Eraser' : 'Brush'} · ${brushRadius} px`;
      if (tool === 'manual') return 'Manual ROI Rect';
      return 'Clean & Inpaint';
    }
    if (activeBadgeLabel !== '—') return `Bubble ${activeBadgeLabel}`;
    return stage === 'translate' ? 'Translate' : 'Typeset';
  }, [api, document, stage, tool, healBrushMode, brushRadius, protectBubbleBorder, activeBadgeLabel]);

  return <TooltipProvider delayDuration={350}><div
    className={`app density-${density.toLowerCase()}`}
    onDragEnter={event => {
      if (activeView !== 'workspace' || !isExternalFileDrag(event.dataTransfer)) return;
      event.preventDefault();
      workspaceDragDepthRef.current += 1;
    }}
    onDragOver={event => {
      if (activeView !== 'workspace' || !isExternalFileDrag(event.dataTransfer)) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = 'copy';
      const overStrip = Boolean(document && (event.target as HTMLElement | null)?.closest?.('.chapter-navigator'));
      const nextZone = overStrip ? 'pagestrip' : 'canvas';
      if (workspaceDropZone !== nextZone) setWorkspaceDropZone(nextZone);
    }}
    onDragLeave={event => {
      if (activeView !== 'workspace' || !isExternalFileDrag(event.dataTransfer)) return;
      workspaceDragDepthRef.current = Math.max(0, workspaceDragDepthRef.current - 1);
      if (workspaceDragDepthRef.current === 0) setWorkspaceDropZone(null);
    }}
    onDrop={event => {
      if (activeView !== 'workspace' || !isExternalFileDrag(event.dataTransfer)) return;
      event.preventDefault();
      const overStrip = Boolean(document && (event.target as HTMLElement | null)?.closest?.('.chapter-navigator'));
      workspaceDragDepthRef.current = 0;
      setWorkspaceDropZone(null);
      if (busy || jobActive) return;
      void extractDroppedFiles(event.dataTransfer).then(dropped => {
        if (dropped.length) onFiles(dropped, { append: overStrip });
      });
    }}
  >
    <input ref={fileInput} className="visually-hidden" type="file" accept=".png,.jpg,.jpeg,.webp,.yui,.yuipack,.yuchiclean,.mangaclean,.cbz,.zip,.pdf" multiple onChange={event => { onFiles([...event.target.files ?? []]); event.target.value = ''; }} />
    <input ref={folderInput} className="visually-hidden" type="file" multiple {...{webkitdirectory:''}} onChange={event=>{const images=[...event.target.files ?? []].filter(file=>/\.(png|jpe?g|webp)$/i.test(file.name)); if (images.length) onFiles(images); else setError('No PNG, JPEG, or WEBP images were found in that folder.'); event.target.value='';}} />
    {activeView === 'home' ? (
      <>
        {saveNotice && <div className="save-notice" role="status">{saveNotice}</div>}
        {error && <div className="error-banner" role="alert"><CircleHelp size={17} /><div><span>{error}</span></div>{!api && <button disabled={busy} onClick={reconnect}>Reconnect</button>}<button aria-label="Dismiss error" onClick={() => { setError(''); setExportIssues(null); }}><X size={16} /></button></div>}
        <AtelierHomeScreen
          currentProject={displayDocument}
          state={state}
          connected={Boolean(api)}
          api={api}
          activeProjectId={activeProjectId}
          activePageThumbnail={originalUrl}
          onOpenProject={choose}
          onOpenFolder={chooseFolder}
          onOpenCommandPalette={() => setPaletteOpen(true)}
          onOpenQA={() => { setActiveView('workspace'); handleStageChange('qa'); }}
          onOpenExport={() => { setActiveView('workspace'); void flushEdits().then(() => setExportOpen(true), reportError); }}
          onNewProject={(details) => {
            const list = addOrUpdateRecentProject({
              seriesTitle: details.series,
              chapterTitle: `Chapter ${details.chapter}`,
              chapterNumber: parseInt(details.chapter, 10) || 1,
              sourceLang: details.sourceLang,
              targetLang: details.targetLang,
              preset: details.preset,
              coverImage: details.coverImage,
              folderPath: details.folderPath || '',
              pagesCount: details.files?.length || 0,
              status: 'detected',
              statusLabel: 'Initialized / Ready',
              imagePaths: details.files?.map(f => (f as any)?.path || f.name)
            });
            const projId = list[0]?.id;
            if (projId) setActiveProjectId(projId);
            if (details.files && details.files.length > 0) {
              bindingProjectIdRef.current = projId || null;
              onFiles(details.files);
            } else {
              bindingProjectIdRef.current = projId || null;
              setSaveNotice(`Project "${details.series} - Ch. ${details.chapter}" initialized (${details.preset}). Select chapter images.`);
              chooseFolder();
            }
          }}
          onResumeSession={() => setActiveView('workspace')}
          onReconnect={reconnect}
          onSelectProjectCard={async (project) => {
            const activeSaved = state.chapter?.savedPath || displayDocument?.savedPath || '';
            const matchesActive =
              Boolean(displayDocument) &&
              (activeProjectId === project.id ||
                (Boolean(project.folderPath) &&
                  Boolean(activeSaved) &&
                  normalizePath(project.folderPath) === normalizePath(activeSaved)));
            if (matchesActive) {
              setActiveView('workspace');
              return;
            }
            const target = getProjectOpenTargets(project);
            if (target.mode !== 'none') {
              const discard = Boolean(displayDocument?.dirty);
              if (discard && !window.confirm('Open another project and discard unsaved changes?')) return;
              void action(async () => {
                await flushEdits();
                await typography.abandon();
                const client = api ?? await connect();
                setApi(client);
                setOperation(`Opening ${project.seriesTitle}…`);
                try {
                  const next =
                    target.mode === 'paths'
                      ? await client.openPaths(target.paths, { discard })
                      : await client.openPath(target.path, discard);
                  frames.clearCache();
                  setActiveProjectId(project.id);
                  const firstThumb = next.chapter?.pages?.[0]?.thumbnail;
                  const reopenedPages = next.chapter?.pages ?? [];
                  const reopenedCount = reopenedPages.length || project.pagesCount;
                  const reopenedDone = reopenedPages.filter(p => p.cleaned || p.translated).length;
                  const reopenedPct = reopenedCount > 0 ? Math.round((reopenedDone / reopenedCount) * 100) : 0;
                  const reopenedStatus =
                    reopenedCount > 0 && reopenedDone >= reopenedCount
                      ? 'approved'
                      : reopenedDone > 0
                        ? 'in_progress'
                        : 'detected';
                  updateProjectInfo(project.id, {
                    pagesCount: reopenedCount,
                    completedPages: reopenedDone,
                    progressPercent: reopenedPct,
                    status: reopenedStatus,
                    statusLabel:
                      reopenedStatus === 'approved'
                        ? 'Selesai'
                        : reopenedStatus === 'in_progress'
                          ? `Diproses (${reopenedDone}/${reopenedCount} hal)`
                          : `${reopenedCount} halaman · Siap dikerjakan`,
                    ...(firstThumb && project.coverSource !== 'volume'
                      ? { coverImage: thumbDataUrl(firstThumb) ?? undefined }
                      : {}),
                    isMissing: false,
                  });
                  if (project.coverSource !== 'volume' && target.path) {
                    void client
                      .getCoverThumb(target.path)
                      .then(res => {
                        if (res.coverImage) {
                          updateProjectInfo(project.id, {
                            coverImage: res.coverImage,
                            coverSource: res.isVolumeCover ? 'volume' : 'page',
                          });
                        }
                      })
                      .catch(() => {});
                  }
                  await refresh(client, true, next, () => {
                    resetSelection();
                    setQueuedPages(new Set());
                    setTool('select');
                    viewport.reset();
                    setActiveView('workspace');
                  });
                } catch (err) {
                  const msg = err instanceof Error ? err.message : String(err);
                  if (/tidak ditemukan|not found|no such file/i.test(msg)) {
                    updateProjectInfo(project.id, { isMissing: true });
                  }
                  throw err;
                }
              }, `Opening ${project.seriesTitle}…`);
              return;
            }
            updateProjectInfo(project.id, { isMissing: true });
            setError(`Lokasi berkas "${project.seriesTitle}" belum tersimpan di riwayat lama. Klik kartunya lalu pilih "Pilih Berkas" atau "Pilih Folder" untuk menautkan ulang.`);
          }}
          activeSettingsSidebar={settings?.fromSidebar ?? null}
          onOpenSettings={(section, fromSidebar) => setSettings({ section, fromSidebar })}
          onDropFiles={files => onFiles(files, { append: false })}
          autosaveStatus={autosaveStatus}
          onRestoreAutosave={restoreAutosaveSession}
          onDismissAutosave={dismissAutosaveSession}
        />
      </>
    ) : (
      <>
        <StudioHeader
          onHome={() => {
            void flushEdits().catch(() => {}).finally(() => {
              syncActiveProjectProgress();
              setActiveView('home');
            });
          }}
          isHome={false}
          stage={stage}
          onStageChange={handleStageChange}
          chapterTitle={displayDocument?.projectName || displayDocument?.sourceName}
          chapterChip={chapterChip}
          onCommandPalette={() => setPaletteOpen(true)}
          leftCollapsed={leftCollapsed}
          onToggleLeft={() => setLeftCollapsed(v => !v)}
          rightCollapsed={rightCollapsed}
          onToggleRight={() => setRightCollapsed(v => !v)}
          processing={jobActive}
          scanBusy={scanBusy}
          translateBusy={translateBusy}
          document={displayDocument}
          busy={busy || running || regionGesture || Boolean(textEditor)}
          tools={document && <ToolRail tool={tool} onTool={activateTool} ready={Boolean(api)} hasPreview={Boolean(preview && !preview.textRegionId)} busy={busy || running || regionGesture || Boolean(textEditor)} canPreview={canPreview} cleanHint={headerCleanHint} onPreview={preparePreview} onHealing={() => { setRightCollapsed(false); setHealingMode('ai-brush'); setTool('heal-brush'); }} />}
          onOpen={choose}
          onOpenFolder={chooseFolder}
          onSave={() => download('project')}
          onSaveYuiPack={() => exportChapterYuiPack()}
          onExport={() => { void flushEdits().then(() => setExportOpen(true), reportError); }}
          onUndo={undo}
          onRedo={redo}
          onSettings={() => setSettings({ section: 'translation' })}
          onTranslate={api && document && !pendingPageId ? translate : undefined}
          onProcess={() => scan()}
          onToggleAll={() => setDetectAll(value => !value)}
          detectAll={detectAll && pageCount > 1}
          pageCount={pageCount}
          pages={document ? { number: pageIndex + 1, previous: goToAdjacentPage(-1), next: goToAdjacentPage(1) } : undefined}
          view={document && <ContextToolbar leftCollapsed={leftCollapsed} rightCollapsed={rightCollapsed} onToggleLeft={() => setLeftCollapsed(value => !value)} onToggleRight={() => setRightCollapsed(value => !value)}>
            <ViewportModeControls controller={viewport} disabled={false} />
            <label><input type="checkbox" checked={showRulers} onChange={event => setShowRulers(event.target.checked)} /> Show pixel rulers</label>
            {state.chapter && queuedPages.size > 0 && <button disabled={!canScan} onClick={() => scan('selected')}>Process selected pages</button>}
            <IconButton label={detectionMode === 'text' ? 'Toggle text boxes' : 'Toggle bubble overlays'} active={showBoxes} onClick={() => setShowBoxes(value => !value)}><Layers3 size={16} /></IconButton>
            <IconButton label="Toggle mask preview" active={showMask} disabled={!maskUrl} onClick={() => setShowMask(value => !value)}><Eye size={16} /></IconButton>
          </ContextToolbar>}
          detectionMode={detectionMode}
          overlayMode={composition.text_mode === 'overlay'}
          onClean={clean}
          canScan={canScan}
          canClean={canCleanSelected}
          cleanHint={headerCleanHint}
        />

        {document && (tool === 'manual' || tool === 'text' || tool.startsWith('mask-')) && (
          <div className="context-toolbar">
            <div className="context-controls">
              {tool === 'manual' && <><span className="context-rect">{autoHealOnRelease ? 'Tarik kotak di kanvas untuk langsung inpaint (Instant Mode)' : 'Tarik kotak Lasso di kanvas — atur ukuran/posisinya lalu klik Hapus Lasso (H)'}</span><FeatureBadge>LASSO</FeatureBadge></>}
              {tool === 'text' && <><span className="context-rect">{manualRect ? `Native area: ${manualRect.join(', ')}` : 'Draw a rectangle directly on the canvas'}</span><FeatureBadge>BOX</FeatureBadge></>}
              {tool.startsWith('mask-') && <><label>Radius <input aria-label="Mask brush radius" type="range" min="1" max="40" value={brushRadius} onChange={event => setBrushRadius(Number(event.target.value))} />{brushRadius}px</label><select aria-label="Preview brush mode" value={tool} onChange={event => activateTool(event.target.value as Tool)}><option value="mask-add">Add to preview mask</option><option value="mask-erase">Erase from preview mask</option></select></>}
            </div>
          </div>
        )}

        {stage === 'qa' && document ? (
          <main className="workarea hf-workarea" style={{ padding: 0 }}>
            <QALightbox
              api={api}
              pages={state.chapter?.pages ?? [{ id: document.pageId, name: document.sourceName, width: document.width, height: document.height, revision: document.revision, dirty: document.dirty, bubbles: document.bubbles.length, cleaned: document.bubbles.some(b => b.cleaning === 'Cleaned'), translated: document.dialogues.some(d => d.text.trim().length > 0) }]}
              activePageId={document.pageId}
              pageStats={pageStats}
              qaReport={qaReport}
              disabled={busy || running}
              onOpenPage={pageId => {
                if (state.chapter && pageId !== document.pageId) switchPage(pageId);
                handleStageChange('typeset');
              }}
              onJumpIssue={jumpToQaIssue}
              onQaReportChange={(nextReport, nextState) => {
                setQaReport(nextReport);
                if (nextState) {
                  setState(prev => {
                    if (!prev.chapter || !nextState.chapter) return nextState;
                    const prevThumbs = new Map(prev.chapter.pages.map(p => [p.id, p.thumbnail]));
                    return {
                      ...nextState,
                      chapter: {
                        ...nextState.chapter,
                        pages: nextState.chapter.pages.map(p =>
                          p.thumbnail ? p : { ...p, thumbnail: prevThumbs.get(p.id) },
                        ),
                      },
                    };
                  });
                }
              }}
              onExportChapter={() => { void flushEdits().then(() => setExportOpen(true), reportError); }}
            />
          </main>
        ) : (
          <main className="workarea hf-workarea">
            {document && !leftCollapsed && !zenHidden && (
              <div className="left-dock-container hf-left-dock" style={{ width: leftWidth }}>
                {state.chapter ? (
                  <ChapterNavigator
                    pendingPageId={pendingPageId}
                    processingPageId={jobActive ? state.job?.currentPageId : null}
                    chapter={state.chapter}
                    selected={queuedPages}
                    expanded={navigatorExpanded}
                    disabled={busy || jobActive}
                    pageStats={pageStats}
                    onExpand={() => setNavigatorExpanded(value => !value)}
                    onCollapse={() => setLeftCollapsed(true)}
                    onPage={switchPage}
                    onHoverPage={preloadPageById}
                    onAdd={addPages}
                    onFolder={addFolder}
                    onDeletePage={deletePage}
                    onDeletePages={deletePages}
                    onReorderPages={reorderPages}
                    onScanSelected={() => scan('selected')}
                    onSetSelected={setQueuedPages}
                    onSelected={(id, checked) => setQueuedPages(previous => { const next = new Set(previous); if (checked) next.add(id); else next.delete(id); return next; })}
                  />
                ) : (
                  <PageNavigator
                    document={document}
                    originalUrl={originalUrl}
                    original={original}
                    working={working}
                    controller={viewport}
                    onCollapse={() => setLeftCollapsed(true)}
                    onOpen={addPages}
                  />
                )}
                <DockResizeHandle side="left" width={leftWidth} minimum={156} maximum={248} onResize={setLeftWidth} />
              </div>
            )}
            {!zenHidden && verticalToolDockNode}

            <div className="canvas-column hf-canvas-column">
              {saveNotice && <div className="save-notice" role="status">{saveNotice}</div>}
              {error && <div className="error-banner" role="alert"><CircleHelp size={17} /><div><span>{error}</span>{exportIssues && <><p>Halaman {exportIssues.pageNumber}: {exportIssues.pageName}. Proyek tetap dapat disimpan.</p><ul style={{ maxHeight: 160, overflowY: 'auto' }}>{exportIssues.issues.map(issue => <li key={issue.dialogueId}><strong>{issue.dialogueLabel}</strong> · {issue.candidateNumber ? `Candidate ${String(issue.candidateNumber).padStart(2, '0')}` : 'Tanpa kandidat terhubung'}<br />{issue.reason}<br />Requested: {issue.requestedFamily} / {issue.requestedWeight} / {issue.requestedSize}px · Actual: {issue.resolvedFamily ?? 'tidak tersedia'} / {issue.resolvedWeight ?? '—'} / {issue.resolvedSize ?? '—'}px<br /><small>Dialogue ID: {issue.dialogueId} · Bubble ID: {issue.bubbleId ?? '—'}</small><br /><button disabled={busy || running || document?.pageId !== exportIssues.pageId || !document?.dialogues.some(text => text.id === issue.dialogueId)} onClick={() => { const text = document?.dialogues.find(text => text.id === issue.dialogueId); if (!text || document?.pageId !== exportIssues.pageId) return; handleStageChange('typeset'); selectDialogue(text.id); setShowTypography(true); setShowSelection(true); viewport.update({ pan: { x: text.x + text.width / 2 - document.width / 2, y: text.y + text.height / 2 - document.height / 2 } }); }}>Pilih dan perbaiki Dialogue</button></li>)}</ul></>}</div>{!api && !exportIssues && <button disabled={busy} onClick={reconnect}>Reconnect</button>}<button aria-label="Dismiss error" onClick={() => { setError(''); setExportIssues(null); }}><X size={16} /></button></div>}
              {document ? (
                <QolCanvasContext.Provider value={qolContextValue}>
                  <CanvasWorkspace
                    bubbleStatuses={bubbleStatuses}
                    detectionMode={detectionMode}
                    showRulers={showRulers}
                    activeLayer={cachedPreview ? null : activeLayer}
                    pcdStage={pcdStage}
                    onPcdStage={nextPcd => { setPcdStage(nextPcd); if (nextPcd !== 'mask' && !preview) setShowMask(false); }}
                    healingStrokes={cachedPreview ? undefined : healingStrokes}
                    healBrushMode={healBrushMode}
                    onCanvasHud={onCanvasHudNode}
                    onPaintActiveChange={setIsPaintingStroke}
                    typography={{ session: typography, dialogues: cachedPreview ? (cachedPreview.dialogues ?? []) : document.dialogues ?? [], selected: cachedPreview ? null : selectedDialogueId, visible: showTypography, coverText: composition.text_mode === 'overlay', onSelect: selectDialogue, onEdit: selectDialogue }}
                    debugOverlay={debugOverlay}
                    showDebugOverlay={showDebugOverlay}
                    onToggleDebugOverlay={() => setShowDebugOverlay(v => !v)}
                    interaction={interaction}
                    editable={Boolean(api) && !pendingPageId && !busy && !running && !textEditor}
                    showRegions={showRegions}
                    showSelection={!cachedPreview && showSelection}
                    onEditText={editTextRegion}
                    onDeselect={() => { setActiveLayer(null); setSelected(new Set()); setSelectedTextIds(new Set()); setActiveTextId(null); setSelectedDialogueId(null); typography.select(null); setPreview(null); setMaskUrl(null); }}
                    onCommitBubble={commitBubbleRect}
                    onCommitRegion={commitRegionRect}
                    onGesture={value => { setRegionGesture(value); if (value) { setSaveNotice(''); setPreview(null); setMaskUrl(null); } }}
                    controller={viewport}
                    original={cachedPreview?.original ?? original}
                    working={cachedPreview?.working ?? working}
                    containers={containers}
                    mask={cachedPreview ? null : mask}
                    width={cachedPreview ? pendingPage!.width : document.width}
                    height={cachedPreview ? pendingPage!.height : document.height}
                    name={cachedPreview ? pendingPage!.name : document.sourceName}
                    bubbles={cachedPreview ? (cachedPreview.bubbles ?? []) : document.bubbles.filter(bubble => !bubble.excluded)}
                    textRegions={cachedPreview ? cachedPreview.textRegions ?? [] : document.textRegions}
                    selected={cachedPreview ? emptySelection : selected}
                    selectedTextId={cachedPreview ? null : activeTextId}
                    tool={pendingPageId ? 'select' : tool}
                    brushRadius={brushRadius}
                    showBoxes={showBoxes}
                    showMask={!cachedPreview && showMask}
                    showOriginal={showOriginal}
                    showWorking={showWorking}
                    layerOpacity={layerOpacity}
                    eyedropperActive={eyedropperActive}
                    pureColor={pureColor}
                    onBrushRadiusChange={setBrushRadius}
                    onSampleColor={rgb => { setPureColor(rgb); setEyedropperActive(false); setHealingMode('pure-paint'); setTool('heal-pure'); }}
                    onBubble={selectFromScript}
                    onRect={handleRectComplete}
                    onBrush={editMask}
                    onText={selectTextRegion}
                  />
                </QolCanvasContext.Provider>
              ) : (
                <div className="empty-workspace">
                  <div className="empty-content">
                    <div className="empty-icon"><MangaCleanLogo size={48} /></div>
                    <h1>Open a page to get started</h1>
                    <p>Press Ctrl+O, or choose a chapter folder.</p>
                    <div className="empty-actions">
                      <button className="text-command primary large" onClick={choose}><FolderOpen size={18} /> Open Image or Project</button>
                      <button className="text-command large" onClick={chooseFolder}>Open Chapter Folder</button>
                    </div>
                    <span className="empty-hint">PNG, JPEG, WEBP, CBZ, ZIP, PDF, or .yui · Processing stays on this computer</span>
                  </div>
                </div>
              )}
            </div>

            {document && !rightCollapsed && !zenHidden && (
              <div className="right-dock-container hf-inspector-dock" inert={Boolean(pendingPageId)} style={{ width: rightWidth }}>
                <InspectorDock document={document} selected={selected} onSelect={selectFromScript} tab="Script" onTab={() => {}} onCollapse={() => setRightCollapsed(true)}>
                  <div key={stage} className="yw-stage-pane">
                  {stage === 'clean' ? (
                    <CleanInspector
                      healEngineMode={healEngineMode}
                      onHealEngineMode={setHealEngineMode}
                      canScan={canScan}
                      scanBusy={scanBusy}
                      scopeAll={detectAll && pageCount > 1}
                      pageCount={pageCount}
                      onToggleAll={() => setDetectAll(v => !v)}
                      onAutoCleanPage={() => scan()}
                      hasManualStrokes={healingStrokes.some(s => s.mode === 'add')}
                      onApplyStrokes={applyHealingRemove}
                      onClearStrokes={() => setHealingStrokes([])}
                      canReCleanRegion={canCleanSelected}
                      onReCleanRegion={() => {
                        if (selectedLassoInfo) cleanLassoBubbles([selectedLassoInfo.id]);
                        else clean();
                      }}
                      lassoActiveTool={tool === 'manual'}
                      onActivateLasso={() => activateTool(tool === 'manual' ? 'select' : 'manual')}
                      selectedLasso={selectedLassoInfo}
                      uncleanedLassoCount={uncleanedLassoBubbles.length}
                      totalLassoCount={manualLassoBubbles.length}
                      onCleanSelectedLasso={() => {
                        if (selectedLassoInfo) cleanLassoBubbles([selectedLassoInfo.id]);
                      }}
                      onCleanAllLasso={() => {
                        if (uncleanedLassoBubbles.length > 0) {
                          cleanLassoBubbles(uncleanedLassoBubbles.map(b => b.id));
                        }
                      }}
                      onDeleteSelectedLasso={() => {
                        if (selectedLassoInfo) removeLassoBubble(selectedLassoInfo.id);
                      }}
                      healBrushMode={tool === 'heal-restore' ? 'restore' : healBrushMode}
                      onHealBrushMode={mode => {
                        if (mode === 'restore') {
                          activateTool('heal-restore');
                        } else {
                          setHealBrushMode(mode);
                          activateTool('heal-brush');
                        }
                      }}
                      brushRadius={brushRadius}
                      onBrushRadius={setBrushRadius}
                      brushHardness={brushHardness}
                      onBrushHardness={setBrushHardness}
                      dilation={healingDilation}
                      onDilation={next => {
                        setHealingDilation(next);
                        const cur = loadAtelierSettings();
                        saveAtelierSettings({ ...cur, inpainting: { ...cur.inpainting, autoDilation: next } });
                      }}
                      autoWhiteHalo={autoWhiteHalo}
                      onAutoWhiteHalo={next => {
                        setAutoWhiteHalo(next);
                        const cur = loadAtelierSettings();
                        saveAtelierSettings({ ...cur, inpainting: { ...cur.inpainting, autoWhiteHalo: next } });
                      }}
                      autoHealOnRelease={autoHealOnRelease}
                      onAutoHealOnRelease={setAutoHealOnRelease}
                      protectBorder={protectBubbleBorder}
                      onProtectBorder={setProtectBubbleBorder}
                      showMaskOverlay={showMask}
                      onShowMaskOverlay={next => {
                        setShowMask(next);
                        if (next && !maskUrl && api) {
                          void api.image('mask').then(url => setMaskUrl(url)).catch(() => {});
                        }
                      }}
                      zenCollapse={zenCollapse}
                      onZenCollapse={setZenCollapse}
                      layerOpacity={layerOpacity}
                      onLayerOpacityChange={(key, val) => setLayerOpacity(prev => ({ ...prev, [key]: val }))}
                      showWorking={showWorking}
                      onToggleWorking={() => setShowWorking(v => !v)}
                      artworkLocked={Boolean(composition.artwork_locked)}
                      onToggleArtworkLock={() => changeComposition({ artwork_locked: !composition.artwork_locked })}
                      disabled={!api || busy || running}
                      openCard={cleanAccordion}
                      onOpenCard={setCleanAccordion}
                      layersNode={
                        <PageLayersStack
                          bubbles={document.bubbles}
                          dialogues={document.dialogues ?? []}
                          textRegions={document.textRegions ?? []}
                          typography={typography}
                          selectedBubbleIds={selected}
                          selectedDialogueId={activeDialogue?.id ?? null}
                          showTypography={showTypography}
                          onToggleTypography={() => setShowTypography(v => !v)}
                          showBoxes={showBoxes}
                          onToggleBoxes={() => setShowBoxes(v => !v)}
                          showWorking={showWorking}
                          onToggleWorking={() => setShowWorking(v => !v)}
                          showMask={showMask}
                          onToggleMask={() => {
                            const next = !showMask;
                            setShowMask(next);
                            if (next && !maskUrl && api) {
                              void api.image('mask').then(url => setMaskUrl(url)).catch(() => {});
                            }
                          }}
                          artworkLocked={Boolean(composition.artwork_locked)}
                          onToggleArtworkLock={() => changeComposition({ artwork_locked: !composition.artwork_locked })}
                          layerOpacity={layerOpacity}
                          onLayerOpacityChange={(key, val) => setLayerOpacity(prev => ({ ...prev, [key]: val }))}
                          onSelectBubble={id => selectFromScript(id, false)}
                          onSelectDialogue={selectDialogue}
                          onReorderBubble={reorderBubbleByOffset}
                          onDeleteBubble={deleteBubbleById}
                          onDeleteDialogue={deleteDialogue}
                          onToggleDialogueVisible={toggleDialogueVisible}
                          disabled={!api || busy || running}
                          compact
                        />
                      }
                      dimensions={{
                        width: resizeWidth,
                        height: resizeHeight,
                        docWidth: document.width,
                        docHeight: document.height,
                        lockAspect,
                        scopeAll: resizeScopeAll,
                        valid: resizeValid,
                        dirty: resizeDirty,
                        onWidthChange: raw => {
                          setResizeWidth(raw);
                          if (lockAspect && document.width > 0) {
                            const n = Number(raw);
                            if (Number.isFinite(n) && n > 0) {
                              setResizeHeight(String(Math.max(64, Math.min(12000, Math.round((n * document.height) / document.width)))));
                            }
                          }
                        },
                        onHeightChange: raw => {
                          setResizeHeight(raw);
                          if (lockAspect && document.height > 0) {
                            const n = Number(raw);
                            if (Number.isFinite(n) && n > 0) {
                              setResizeWidth(String(Math.max(64, Math.min(12000, Math.round((n * document.width) / document.height)))));
                            }
                          }
                        },
                        onToggleLock: () => setLockAspect(v => !v),
                        onApply: applyPageResize,
                        onReset: () => {
                          setResizeWidth(String(document.width));
                          setResizeHeight(String(document.height));
                        },
                      }}
                    />
                  ) : stage === 'translate' ? (
                    <TranslateInspector
                      document={document}
                      detectAll={detectAll}
                      pageCount={pageCount}
                      onToggleAll={() => setDetectAll(v => !v)}
                      activeBubbleId={active?.id ?? null}
                      activeTextId={activeTextId}
                      overflowIds={overflowIds}
                      approvedIds={approvedBubbles}
                      translateBusy={translateBusy}
                      disabled={!api || busy || running || Boolean(pendingPageId)}
                      includeFreeText={includeFreeText}
                      onIncludeFreeText={setIncludeFreeText}
                      onlyEmptyOrChanged={onlyEmptyOrChanged}
                      onOnlyEmptyOrChanged={setOnlyEmptyOrChanged}
                      onTranslate={translate}
                      onSelectBubble={id => selectFromScript(id, false)}
                      onSelectTextRegion={selectTextRegion}
                      onOpenSettings={() => setSettings({ section: 'translation' })}
                      onOpenGlossary={() => setGlossaryOpen(true)}
                      onOpenManualBridge={() => setManualBridgeOpen(true)}
                    />
                  ) : (
                    <>
                      {tool === 'manual' && manualRect && <button disabled={!api || busy || jobActive} onClick={addManualBubble}>Add manual bubble region</button>}
                      {active?.manualRegion && <button disabled={!api || busy || jobActive || active.hasAppliedMask} title={active.hasAppliedMask ? 'Undo cleaning before deleting this region' : 'Keep linked text and artwork'} onClick={deleteManualBubble}>Delete manual bubble region</button>}
                      {linkedDialogues.length > 1 && <TypographyLayerList session={typography} dialogues={linkedDialogues} selected={activeDialogue?.id ?? null} onSelect={selectDialogue} />}
                      <TypographyControls
                        api={api}
                        session={typography}
                        selected={activeDialogue}
                        disabled={!api || busy || running || regionGesture}
                        bubbleHeader={bubbleHeaderNode}
                        activeBadge={activeBadgeLabel}
                        onPrevBubble={() => cycleBubble(-1)}
                        onNextBubble={() => cycleBubble(1)}
                        allDialogues={document.dialogues ?? []}
                        onSelectDialogue={selectDialogue}
                        boxBounds={selectedBoxBounds}
                        canDraftEmptyBubble={Boolean((selected.size === 1 || activeText || manualRect) && !activeDialogue && api)}
                        draftAnchorKey={active?.id ?? activeText?.id ?? (manualRect ? manualRect.join(',') : null)}
                        onEnsureDialogue={ensureDialogueForSelection}
                        advancedOpen={typesetAdvancedOpen}
                        onAdvancedOpenChange={setTypesetAdvancedOpen}
                        activePresetSlot={activePresetSlot}
                        onApplyPreset={applyTypographyPreset}
                        pageWidth={document.width}
                        standardFontSize={composition.standard_font_size ?? null}
                        maskGapRatio={composition.mask_gap_ratio ?? null}
                        onChangePageTypeset={patch => changeComposition(patch)}
                        layersNode={
                          <PageLayersStack
                            bubbles={document.bubbles}
                            dialogues={document.dialogues ?? []}
                            textRegions={document.textRegions ?? []}
                            typography={typography}
                            selectedBubbleIds={selected}
                            selectedDialogueId={activeDialogue?.id ?? null}
                            showTypography={showTypography}
                            onToggleTypography={() => setShowTypography(v => !v)}
                            showBoxes={showBoxes}
                            onToggleBoxes={() => setShowBoxes(v => !v)}
                            showWorking={showWorking}
                            onToggleWorking={() => setShowWorking(v => !v)}
                            showMask={showMask}
                            onToggleMask={() => {
                              const next = !showMask;
                              setShowMask(next);
                              if (next && !maskUrl && api) {
                                void api.image('mask').then(url => setMaskUrl(url)).catch(() => {});
                              }
                            }}
                            artworkLocked={Boolean(composition.artwork_locked)}
                            onToggleArtworkLock={() => changeComposition({ artwork_locked: !composition.artwork_locked })}
                            layerOpacity={layerOpacity}
                            onLayerOpacityChange={(key, val) => setLayerOpacity(prev => ({ ...prev, [key]: val }))}
                            onSelectBubble={id => selectFromScript(id, false)}
                            onSelectDialogue={selectDialogue}
                            onReorderBubble={reorderBubbleByOffset}
                            onDeleteBubble={deleteBubbleById}
                            onDeleteDialogue={deleteDialogue}
                            onToggleDialogueVisible={toggleDialogueVisible}
                            disabled={!api || busy || running || regionGesture}
                          />
                        }
                        overflowAlert={
                          overflowEntries.length > 0
                            ? {
                                label: overflowEntries[0].label,
                                onJump: () => jumpToOverflowEntry(overflowEntries[0]),
                              }
                            : null
                        }
                      />
                    </>
                  )}
                  </div>
                </InspectorDock>
                <DockResizeHandle side="right" width={rightWidth} minimum={256} maximum={332} onResize={setRightWidth} />
              </div>
            )}
          </main>
        )}

        <WorkspaceStatusBar
          controller={viewport}
          connected={Boolean(api)}
          document={displayDocument}
          job={state.job}
          selected={selected.size}
          tool={tool}
          activeContext={activeStatusContext}
          chapterChip={chapterChip}
          centerControls={
            displayDocument && stage !== 'qa' ? (
              <CanvasStatusControls
                controller={viewport}
                pcdStage={pcdStage}
                onPcdStage={nextPcd => {
                  setPcdStage(nextPcd);
                  if (nextPcd !== 'mask' && !preview) setShowMask(false);
                }}
                showDebugOverlay={showDebugOverlay}
                onToggleDebugOverlay={() => setShowDebugOverlay(v => !v)}
              />
            ) : undefined
          }
          rightControls={
            displayDocument && stage !== 'qa' ? <CanvasZoomStrip controller={viewport} /> : undefined
          }
          errorCount={overflowEntries.length}
          onJumpError={overflowEntries.length > 0 ? jumpToNextOverflow : undefined}
          onCancel={activeJob ? () => { if (api) void api.post(`/v1/jobs/${activeJob.id}/cancel`).catch(reportError); } : undefined}
        />
      </>
    )}

    <CommandPalette
      open={paletteOpen}
      commands={paletteCommands}
      onClose={() => setPaletteOpen(false)}
    />

    <LiveProgressDock
      job={manualBridgeOpen && activeJob?.type === 'manual-ocr' ? null : activeJob}
      operationMessage={operationMessage}
      operationProgress={operationProgress}
      onCancel={activeJob ? () => { if (api) void api.post(`/v1/jobs/${activeJob.id}/cancel`).catch(reportError); } : undefined}
    />
    {manualBridgeOpen && document && api && (
      <ManualBridgeModal
        api={api}
        initialScope={detectAll && pageCount > 1 ? 'chapter' : 'page'}
        pageCount={pageCount}
        activePageNumber={Math.max(1, pageIndex + 1)}
        includeFreeText={includeFreeText}
        activeJob={state.job}
        sourceName={document.sourceName}
        onClose={() => setManualBridgeOpen(false)}
        onJobStarted={job => setState(prev => ({ ...prev, job }))}
        onApplied={handleManualBridgeApplied}
      />
    )}
    {manualBridgeToast && activeView === 'workspace' && (
      <ManualBridgeToast
        appliedCount={manualBridgeToast.appliedCount}
        skippedExistingCount={manualBridgeToast.skippedExistingCount}
        undoBusy={busy || running}
        onUndo={() => undoManualBridge(manualBridgeToast.batchId)}
        onDismiss={() => setManualBridgeToast(null)}
      />
    )}
    {textEditor && <SourceTextDialog session={textEditor} busy={busy} error={textEditorError} onClose={() => { if (!busy) setTextEditor(null); }} onSave={value => void saveEditorText(value)} />}
    {settings && <PreferencesDialog api={api} needsGeminiKey={Boolean(settings.needsGeminiKey)} initialSection={settings.section} onClose={() => setSettings(null)} density={density} onDensity={setDensity} exportFormat={exportFormat} onExportFormat={setExportFormat} provider={provider} onProvider={setProvider} detectionMode={detectionMode} onDetectionMode={mode => { setDetectionMode(mode); setShowBoxes(true); resetSelection(); if (tool.startsWith('mask-')) setTool('select'); }} textMode={composition.text_mode ?? 'clean'} onTextMode={document && api ? mode => changeComposition({text_mode:mode}) : undefined} includeFreeText={includeFreeText} onIncludeFreeText={setIncludeFreeText} busy={busy || jobActive || regionGesture || Boolean(textEditor)} onAtelierSettingsApplied={nextSettings => { setProvider(nextSettings.bubbleOcr.detectionModel); setInpaintEngine(nextSettings.inpainting.defaultEngine); setHealingDilation(nextSettings.inpainting.autoDilation); setMethod(nextSettings.inpainting.defaultEngine === 'opencv' ? 'Telea Inpainting' : 'Auto / Recommended'); setAutoSaveIntervalSec(nextSettings.appearance.autoSaveIntervalSec ?? 180); }} onReset={() => { setDensity('Balanced'); setLeftCollapsed(false); setRightCollapsed(false); setLeftWidth(172); setRightWidth(274); viewport.reset(); }} />}
    {glossaryOpen && api && <GlossaryDialog api={api} onClose={() => setGlossaryOpen(false)} />}
    {exportOpen && document && api && (
      <QuickExportDialog
        onClose={() => setExportOpen(false)}
        onExport={kind => { setExportOpen(false); download(kind); }}
        width={document.width}
        height={document.height}
        busy={busy || running}
        chapterCount={state.chapter?.pages.length ?? 1}
        currentPageNumber={pageIndex >= 0 ? pageIndex + 1 : 1}
        onExportZip={(kind, range) => { setExportOpen(false); exportChapterZip(kind, range); }}
        onExportCbz={(kind, range) => { setExportOpen(false); exportChapterCbz(kind, range); }}
        onExportPdf={(scope, range) => { setExportOpen(false); exportChapterPdf(scope, range); }}
        onExportKrita={(scope, range) => { setExportOpen(false); exportKritaOra(scope, range); }}
        onExportPsd={(scope, range) => { setExportOpen(false); exportLayeredPsd(scope, range); }}
        onExportYuiPack={range => { setExportOpen(false); exportChapterYuiPack(range); }}
        onExportPages={state.chapter ? (kind, range) => { setExportOpen(false); exportChapterFolder(kind, range); } : undefined}
        onRunExportPreset={(formats, range, presetName) => { setExportOpen(false); runExportBatchPreset(formats, range, presetName); }}
        typographyNotice={<TypographyExportNotice session={typography} count={document.dialogues.filter(d => d.visible).length} />}
      />
    )}
    {activeView === 'workspace' && workspaceDropZone && (
      <div className="workspace-drop-overlay" role="status" aria-live="polite">
        <div className="workspace-drop-card">
          <Upload size={26} style={{ color: 'var(--accent)' }} aria-hidden="true" />
          <strong>
            {workspaceDropZone === 'pagestrip'
              ? 'Tambah ke Chapter Aktif (Page Strip)'
              : 'Buka Gambar, Arsip, atau PDF Baru'}
          </strong>
          <span>PNG, JPG, WEBP, CBZ, ZIP, PDF, atau .yui</span>
        </div>
      </div>
    )}
    <Toaster
      position="bottom-right"
      theme="dark"
      toastOptions={{
        className: 'hf-sonner-toast',
      }}
    />
  </div></TooltipProvider>;
}
