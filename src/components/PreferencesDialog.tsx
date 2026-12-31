import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from 'react';
import { createPortal } from 'react-dom';
import { getVersion } from '@tauri-apps/api/app';
import {
  Cpu,
  FolderCog,
  Info,
  Languages,
  SlidersHorizontal,
  Type,
  X,
} from 'lucide-react';
import {
  fetchSystemTelemetry,
  pickExportDirectory,
  type Api,
  type DetectionMode,
  type SystemCacheInfo,
  type SystemTelemetry,
} from '../api';
import { MangaCleanLogo } from './YuchiCleanIcons';
import { PromptEditorDialog } from './PromptEditorDialog';
import { ShortcutsDialog } from './ShortcutsDialog';
import {
  DEFAULT_ATELIER_SETTINGS,
  DEFAULT_SHORTCUT_BINDINGS,
  loadAtelierSettings,
  saveAtelierSettings,
  type AtelierSettings,
  type StylePreset,
} from '../utils/settingsStorage';
import { Button, ConfirmDialog, Toast } from './settings/SettingsPrimitives';
import {
  AboutTab,
  AdvancedTab,
  DETECTION_ENGINES,
  EngineTab,
  FontsTab,
  formatCacheBytes,
  GeneralExportTab,
  MANAGEABLE_MODELS,
  TranslationTab,
  type ManageableModelSpec,
  type SharedDeviceStatus,
  type SupportedProvider,
} from './settings/SettingsTabs';

export { QuickExportDialog, type ExportBatchFormat } from './QuickExportDialog';

export type Density = 'Balanced' | 'Compact' | 'Comfortable';
export type SettingsSectionId = 'translation' | 'engine' | 'fonts' | 'display' | 'advanced' | 'about';

export type ApiKeyStatus =
  | { state: 'empty' }
  | { state: 'untested' }
  | { state: 'testing' }
  | { state: 'connected'; latencyMs: number }
  | { state: 'error'; reason: string };

export interface SettingsDialogState {
  dirtyCount: number;
  advancedOpen: boolean;
  activeSubDialog: null | 'prompt' | 'shortcuts';
  apiKeyStatus: ApiKeyStatus;
  downloadingModelId: string | null;
  downloadProgress: number;
}

export type TranslationSettings = {
  configured: boolean;
  model: string;
  endpointModel?: string;
  style: string;
  promptPreset?: string;
  customPrompt?: string;
  providerName?: string;
  langPair?: string;
  translationMode?: string;
  rememberKey?: boolean;
  autoPickCheapest?: boolean;
  modelStrategy?: 'cheapest' | 'balanced' | 'manual';
  keyPreview?: string;
  configPath?: string;
  latencyMs?: number;
  availableModels?: string[];
  modelAdjusted?: boolean;
};

const FALLBACK_APP_VERSION = '1.5.2';

const FALLBACK_PRESETS: StylePreset[] = [
  {
    id: 'natural-id',
    name: 'Natural Santai',
    sublabel: 'Dialog manga natural · konsisten aku/kamu',
    prompt:
      'Translate into natural, conversational everyday manga dialogue. Lock first/second-person pronouns consistently to aku/kamu unless hierarchy clearly demands otherwise.',
    builtin: true,
  },
];

const MODEL_CHOICES: Record<SupportedProvider, string[]> = {
  gemini: [
    'gemini-2.5-flash-lite',
    'gemini-3.5-flash-lite',
    'gemini-2.5-flash',
    'gemini-2.5-pro',
    'gemini-2.0-flash-lite',
    'gemini-2.0-flash',
  ],
  openai: ['gpt-4o-mini', 'gpt-4.1-mini', 'gpt-4.1-nano', 'gpt-4o', 'gpt-4.1'],
  deepseek: ['deepseek-chat', 'deepseek-reasoner'],
};

const NAV_ITEMS: ReadonlyArray<{
  id: SettingsSectionId;
  label: string;
  subtitle: string;
}> = [
  {
    id: 'translation',
    label: 'Terjemahan',
    subtitle: 'Atur penyedia AI, kunci API, gaya bahasa, dan uji hasil terjemahan.',
  },
  {
    id: 'engine',
    label: 'Engine & AI',
    subtitle: 'Pantau perangkat keras, pilih model lokal, dan atur akselerasi.',
  },
  {
    id: 'fonts',
    label: 'Font Komik',
    subtitle: 'Atur font utama, pratinjau di balon bicara, dan pilih preset tipografi.',
  },
  {
    id: 'display',
    label: 'Umum & Ekspor',
    subtitle: 'Atur format keluaran, folder tujuan, bahasa, dan simpan otomatis.',
  },
  {
    id: 'advanced',
    label: 'Lanjutan',
    subtitle: 'Sesuaikan perilaku editor, pintasan keyboard, dan penyimpanan lokal.',
  },
  {
    id: 'about',
    label: 'Tentang',
    subtitle: 'Informasi aplikasi, status perangkat lokal, dan riwayat perubahan.',
  },
];

const CANDIDATE_FONTS = [
  'Komika Text Kaps',
  'Komika Text Tight',
  'CCMeanwhile',
  'Architects Daughter',
  'Shadows Into Light',
  'Cormorant Garamond',
  'CC Wild Words',
  'Anime Ace',
  'Bangers',
  'Manga Temple',
  'Comic Neue',
  'Comic Sans MS',
  'Cambria Math',
  'Segoe UI',
  'Arial',
] as const;

const SYSTEM_ALWAYS_AVAILABLE_FONTS = new Set([
  'segoe ui',
  'arial',
  'comic sans ms',
  'cambria math',
  'georgia',
]);

const DEFAULT_PRESET_FONTS: Record<1 | 2 | 3 | 4 | 5, string> = {
  1: 'Komika Text Kaps',
  2: 'Komika Text Tight',
  3: 'CCMeanwhile',
  4: 'Architects Daughter',
  5: 'Shadows Into Light',
};

const fontAvailabilityCache = new Map<string, boolean>();

function isFontAvailableInRuntime(family: string): boolean {
  const clean = family.trim();
  if (!clean) return false;
  const key = clean.toLowerCase();
  if (SYSTEM_ALWAYS_AVAILABLE_FONTS.has(key)) return true;
  if (fontAvailabilityCache.has(key)) return fontAvailabilityCache.get(key)!;

  if (typeof window === 'undefined' || typeof window.document === 'undefined') {
    return true;
  }

  try {
    // Check dynamically loaded FontFace entries first (e.g. via "Tambah font")
    if (window.document.fonts) {
      for (const face of window.document.fonts) {
        if (face.status === 'loaded' && face.family.replace(/^['"]|['"]$/g, '').toLowerCase() === key) {
          fontAvailabilityCache.set(key, true);
          return true;
        }
      }
    }

    const canvas = window.document.createElement('canvas');
    const ctx = canvas.getContext('2d');
    if (!ctx) return false;

    const testText = 'mmmmmmmmmmlliWMQ0123456789The quick brown fox';
    const baseFamilies = ['monospace', 'serif', 'sans-serif'] as const;
    const escaped = clean.replace(/"/g, '\\"');
    let detected = false;

    for (const base of baseFamilies) {
      ctx.font = `72px ${base}`;
      const baseWidth = ctx.measureText(testText).width;
      ctx.font = `72px "${escaped}", ${base}`;
      const testWidth = ctx.measureText(testText).width;
      if (Math.abs(testWidth - baseWidth) > 0.5) {
        detected = true;
        break;
      }
    }

    fontAvailabilityCache.set(key, detected);
    return detected;
  } catch {
    return false;
  }
}

const DEFAULT_SAMPLE_LINE = 'みんなの驚きで土砂降りになった';

function samplePreviewForPreset(presetId: string, langPair: string): string {
  const isEn = langPair.toUpperCase().endsWith('EN');
  if (isEn) {
    if (presetId === 'formal-historical') return 'Because of everyone’s astonishment, a heavy downpour began.';
    if (presetId === 'faithful-literal') return 'With everyone’s surprise, it turned into a downpour.';
    if (presetId === 'action-shounen') return 'Everyone was so shocked it started pouring cats and dogs!';
    if (presetId === 'seinen-drama') return 'Their collective shock brought on a sudden downpour.';
    return 'Everyone was so shocked that it started pouring rain.';
  }
  if (presetId === 'casual-gaul') return 'Gara-gara semuanya kaget, langsung hujan deras banget.';
  if (presetId === 'seinen-drama') return 'Keterkejutan semua orang seketika menurunkan hujan deras.';
  if (presetId === 'action-shounen') return 'Saking kagetnya semua, hujan deras langsung mengguyur!';
  if (presetId === 'formal-historical') return 'Karena keterkejutan semua orang, turunlah hujan yang deras.';
  if (presetId === 'faithful-literal') return 'Karena keterkejutan semua orang, hujan menjadi sangat deras.';
  return 'Saking kagetnya semua, turun hujan deras.';
}

function cleanModelId(value: string): string {
  return value.trim().replace(/^models\//i, '').trim();
}

function normalizeProvider(raw: string | undefined): SupportedProvider {
  const lower = (raw || '').trim().toLowerCase();
  if (lower === 'openai' || lower === 'deepseek' || lower === 'gemini') return lower;
  return 'gemini';
}

function detectKeySignature(raw: string): 'gemini' | 'openai' | null {
  const trimmed = raw.trim();
  if (/^AIza[0-9A-Za-z_-]{20,}$/.test(trimmed)) return 'gemini';
  if (/^AQ\.[0-9A-Za-z._-]{20,}$/.test(trimmed)) return 'gemini';
  if (/^sk-[A-Za-z0-9_-]{16,}$/.test(trimmed)) return 'openai';
  return null;
}

function formatTestErrorBadge(message: string): string {
  if (/401|unauthorized|rejected the api key/i.test(message)) return 'Key ditolak (401)';
  if (/403|denied/i.test(message)) return 'Akses ditolak (403)';
  if (/400|invalid.*key|paste the full api key/i.test(message)) return 'API key tidak valid (400)';
  if (/404|unavailable/i.test(message)) return 'Model tidak tersedia (404)';
  if (/429|quota|rate limit/i.test(message)) return 'Kuota habis (429)';
  if (/503|temporarily unavailable/i.test(message)) return 'Layanan sibuk (503)';
  if (/timeout|reach/i.test(message)) return 'Koneksi timeout';
  if (/offline/i.test(message)) return 'Engine offline';
  return message.length > 42 ? `${message.slice(0, 39)}...` : message;
}

function buildNormalizedDraft(detectionMode: DetectionMode): AtelierSettings {
  const loaded = loadAtelierSettings() as Partial<AtelierSettings>;
  const defaults = DEFAULT_ATELIER_SETTINGS ?? ({} as Partial<AtelierSettings>);
  const defaultTranslate = defaults.translate ?? {
    langPair: 'JA → ID',
    translationMode: 'per_page' as const,
    providerName: 'gemini' as const,
    model: 'gemini-2.5-flash-lite',
    modelStrategy: 'cheapest' as const,
    autoPickCheapest: true,
    rememberKey: true,
    activePresetId: 'natural-id',
    customPrompt: '',
    presets: FALLBACK_PRESETS,
  };
  const loadedTranslate = loaded.translate ?? defaultTranslate;
  const initialPresets = loadedTranslate.presets?.length
    ? loadedTranslate.presets
    : (defaultTranslate.presets?.length ? defaultTranslate.presets : FALLBACK_PRESETS);

  const defaultAppearance = defaults.appearance ?? {
    theme: 'sumi-dark' as const,
    defaultExportFormat: 'cbz' as const,
    exportFolder: '~/Yuchi/Exports',
    uiLanguage: 'id' as const,
    autoSaveIntervalSec: 180 as const,
  };
  const defaultTypography = defaults.typography ?? {
    defaultFont: 'Komika Text Kaps',
    defaultPresetSlot: 1 as const,
    autoFitDefault: true,
    defaultFontSize: 22,
    defaultLineHeight: 1.15,
    autoDiamondWrap: true,
    defaultStrokeWidth: 2,
  };
  const defaultShortcuts = defaults.shortcuts ?? {
    approveNext: 'Ctrl+Enter',
    healingBrush: 'B',
    rectRepair: 'L',
    restoreBrush: 'W',
    peekRaw: 'Space',
    bindings: { ...(DEFAULT_SHORTCUT_BINDINGS ?? {}) },
  };
  const loadedShortcuts = loaded.shortcuts ?? defaultShortcuts;

  const defaultBubbleOcr: AtelierSettings['bubbleOcr'] = defaults.bubbleOcr ?? {
    detectionModel: 'majime_v2',
    yoloConfidence: 0.45,
    boxPadding: 4,
    autoMergeOverlapping: true,
    ocrEngine: 'ogkalu',
  };
  const defaultInpainting: AtelierSettings['inpainting'] = defaults.inpainting ?? {
    defaultEngine: 'lama',
    autoDilation: 2,
    vramPolicy: 'keep_in_vram',
  };

  return {
    translate: {
      ...defaultTranslate,
      ...loadedTranslate,
      providerName: normalizeProvider(loadedTranslate.providerName),
      langPair: loadedTranslate.langPair?.toUpperCase().endsWith('EN') ? 'JA → EN' : 'JA → ID',
      model: cleanModelId(loadedTranslate.model || defaultTranslate.model || 'gemini-2.5-flash-lite'),
      activePresetId: loadedTranslate.activePresetId || initialPresets[0].id,
      customPrompt: loadedTranslate.customPrompt ?? '',
      presets: initialPresets,
    },
    bubbleOcr: {
      ...defaultBubbleOcr,
      ...loaded.bubbleOcr,
      detectionModel:
        detectionMode === 'text'
          ? 'ogkalu'
          : ((loaded.bubbleOcr?.detectionModel === 'yolo_shima' || loaded.bubbleOcr?.detectionModel === 'majime_v1')
              ? 'majime_v2'
              : (loaded.bubbleOcr?.detectionModel || 'majime_v2')),
    },
    inpainting: {
      ...defaultInpainting,
      ...loaded.inpainting,
      defaultEngine: loaded.inpainting?.defaultEngine === 'opencv' ? 'opencv' : 'lama',
    },
    appearance: {
      ...defaultAppearance,
      ...loaded.appearance,
    },
    typography: {
      ...defaultTypography,
      ...loaded.typography,
      defaultPresetSlot: (loaded.typography?.defaultPresetSlot ?? defaultTypography.defaultPresetSlot ?? 1) as 1 | 2 | 3 | 4 | 5,
      presetFonts: {
        ...DEFAULT_PRESET_FONTS,
        ...(defaultTypography.presetFonts ?? {}),
        ...(loaded.typography?.presetFonts ?? {}),
      },
      customFonts: Array.isArray(loaded.typography?.customFonts) ? [...loaded.typography.customFonts] : [],
      autoFitDefault: loaded.typography?.autoFitDefault ?? defaultTypography.autoFitDefault ?? true,
    },
    shortcuts: {
      ...defaultShortcuts,
      ...loadedShortcuts,
      bindings: {
        ...(DEFAULT_SHORTCUT_BINDINGS ?? {}),
        ...(loadedShortcuts.bindings ?? {}),
      },
    },
  };
}

function countSettingsDiff(
  base: AtelierSettings,
  current: AtelierSettings,
  hasUnsavedKeyInput: boolean,
  downloadedModelCount = 0,
): number {
  let count = 0;
  if (base.translate.providerName !== current.translate.providerName) count++;
  if (base.translate.langPair !== current.translate.langPair) count++;
  if (hasUnsavedKeyInput) count++;
  if (cleanModelId(base.translate.model) !== cleanModelId(current.translate.model)) count++;
  if (base.translate.activePresetId !== current.translate.activePresetId) count++;
  if ((base.translate.customPrompt ?? '').trim() !== (current.translate.customPrompt ?? '').trim()) count++;
  if (JSON.stringify(base.translate.presets ?? []) !== JSON.stringify(current.translate.presets ?? [])) count++;
  if (base.bubbleOcr.detectionModel !== current.bubbleOcr.detectionModel) count++;
  if (base.bubbleOcr.ocrEngine !== current.bubbleOcr.ocrEngine) count++;
  if (base.inpainting.defaultEngine !== current.inpainting.defaultEngine) count++;
  if (base.appearance.defaultExportFormat !== current.appearance.defaultExportFormat) count++;
  if (base.appearance.exportFolder !== current.appearance.exportFolder) count++;
  if (base.appearance.uiLanguage !== current.appearance.uiLanguage) count++;
  if ((base.appearance.autoSaveIntervalSec ?? 180) !== (current.appearance.autoSaveIntervalSec ?? 180)) count++;
  if (base.typography.defaultFont !== current.typography.defaultFont) count++;
  if (base.typography.defaultPresetSlot !== current.typography.defaultPresetSlot) count++;
  if (JSON.stringify(base.typography.presetFonts ?? {}) !== JSON.stringify(current.typography.presetFonts ?? {})) count++;
  if (JSON.stringify(base.typography.customFonts ?? []) !== JSON.stringify(current.typography.customFonts ?? [])) count++;
  if (base.typography.autoFitDefault !== current.typography.autoFitDefault) count++;
  count += downloadedModelCount;
  return count;
}

export function ModalFrame({
  title,
  onClose,
  children,
  className = '',
  ariaLabelledBy,
  skipAutoFocus = false,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  className?: string;
  ariaLabelledBy?: string;
  skipAutoFocus?: boolean;
}) {
  const modal = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const previous = window.document.activeElement as HTMLElement | null;
    if (!skipAutoFocus) {
      const initialTarget =
        modal.current?.querySelector<HTMLElement>('[data-autofocus]:not(:disabled)') ??
        modal.current?.querySelector<HTMLElement>('input:not([type="checkbox"]):not(:disabled), select:not(:disabled), button:not(:disabled)');
      initialTarget?.focus();
    }
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        if (window.document.querySelector('[data-settings-subdialog-open="true"]')) return;
        if (window.document.querySelector('[data-atelier-select-open="true"]')) return;
        event.preventDefault();
        event.stopPropagation();
        close.current();
      }
      if (event.key === 'Tab') {
        if (window.document.querySelector('[data-settings-subdialog-open="true"]')) return;
        const items = [
          ...(modal.current?.querySelectorAll<HTMLElement>(
            'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex="0"]',
          ) ?? []),
        ].filter(el => el.offsetParent !== null || el.getClientRects().length > 0);
        const first = items[0];
        const last = items.at(-1);
        if (!first || !last) return;
        const inside = modal.current?.contains(window.document.activeElement) ?? false;
        if (!inside) {
          event.preventDefault();
          (event.shiftKey ? last : first).focus();
        } else if (event.shiftKey && window.document.activeElement === first) {
          event.preventDefault();
          last.focus();
        } else if (!event.shiftKey && window.document.activeElement === last) {
          event.preventDefault();
          first.focus();
        }
      }
    };
    window.addEventListener('keydown', key, true);
    return () => {
      window.removeEventListener('keydown', key, true);
      previous?.focus();
    };
  }, [skipAutoFocus]);
  return createPortal(
    <div
      className="studio-modal-backdrop"
      onPointerDown={event => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className={`studio-modal ${className}`}
        ref={modal}
        role="dialog"
        aria-modal="true"
        aria-labelledby={ariaLabelledBy || undefined}
        aria-label={ariaLabelledBy ? undefined : title}
      >
        {!className.includes('atelier-settings-modal') && (
          <div className="studio-modal-heading">
            <h2>{title}</h2>
            <button aria-label={`Close ${title}`} onClick={onClose}>
              <X size={18} />
            </button>
          </div>
        )}
        {children}
      </div>
    </div>,
    window.document.body,
  );
}

export function PreferencesDialog(props: {
  api: Api | null;
  onClose: () => void;
  needsGeminiKey?: boolean;
  initialSection?: SettingsSectionId;
  density: Density;
  onDensity: (value: Density) => void;
  exportFormat: 'png' | 'jpeg';
  onExportFormat: (value: 'png' | 'jpeg') => void;
  provider: string;
  onProvider: (value: string) => void;
  detectionMode: DetectionMode;
  onDetectionMode: (mode: DetectionMode) => void;
  textMode: 'clean' | 'overlay';
  onTextMode?: (mode: 'clean' | 'overlay') => void;
  busy: boolean;
  onReset: () => void;
  includeFreeText?: boolean;
  onIncludeFreeText?: (value: boolean) => void;
  onAtelierSettingsApplied?: (settings: AtelierSettings) => void;
}) {
  const resolvedInitialSection: SettingsSectionId = props.initialSection ?? 'translation';
  const initialDraft = useMemo(() => buildNormalizedDraft(props.detectionMode), [props.detectionMode]);
  const [baseline, setBaseline] = useState<AtelierSettings>(initialDraft);
  const [draft, setDraft] = useState<AtelierSettings>(initialDraft);

  const [apiKeyInput, setApiKeyInput] = useState('');
  const [editingKey, setEditingKey] = useState(false);
  const [keyDirty, setKeyDirty] = useState(false);
  const [showKey, setShowKey] = useState(false);
  const [configInfo, setConfigInfo] = useState<TranslationSettings | null>(null);
  const [discoveredModels, setDiscoveredModels] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const [verifiedForKey, setVerifiedForKey] = useState<string | null>(null);

  const [apiKeyStatus, setApiKeyStatus] = useState<ApiKeyStatus>({ state: 'empty' });
  const [activeSection, setActiveSection] = useState<SettingsSectionId>(resolvedInitialSection);
  const [activeSubDialog, setActiveSubDialog] = useState<null | 'prompt' | 'shortcuts'>(null);
  const [confirmAction, setConfirmAction] = useState<null | 'discard' | 'clearCache'>(null);
  const [appVersion, setAppVersion] = useState<string>(FALLBACK_APP_VERSION);
  const [cacheInfo, setCacheInfo] = useState<SystemCacheInfo | null>(null);
  const [cacheBusy, setCacheBusy] = useState(false);

  const [downloadingModelId, setDownloadingModelId] = useState<string | null>(null);
  const [downloadProgress, setDownloadProgress] = useState<number>(0);
  const [extraInstalledModels, setExtraInstalledModels] = useState<string[]>([]);
  const [catalogFonts, setCatalogFonts] = useState<string[]>([]);

  const [sampleInput, setSampleInput] = useState(DEFAULT_SAMPLE_LINE);
  const [sampleOutput, setSampleOutput] = useState<string | null>(null);
  const [sampleLoading, setSampleLoading] = useState(false);
  const [sampleError, setSampleError] = useState<string | null>(null);

  const [telemetry, setTelemetry] = useState<SystemTelemetry | null>(null);
  const [enginePrefs, setEnginePrefs] = useState<{
    executionProvider: 'auto' | 'cpu';
    directmlAvailable: boolean;
    activeProvider: string;
  }>({ executionProvider: 'auto', directmlAvailable: true, activeProvider: 'Auto (DirectML siap)' });
  const [enginePrefsBusy, setEnginePrefsBusy] = useState(false);

  const keyInputRef = useRef<HTMLInputElement>(null);
  const fontFileInputRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const navBtnRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const verifySeqRef = useRef(0);
  const userEditedTranslateRef = useRef(false);
  const downloadTimerRef = useRef<ReturnType<typeof setInterval> | null>(null);

  // App version from Tauri
  useEffect(() => {
    let cancelled = false;
    if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
      void getVersion()
        .then(v => {
          if (!cancelled && v && v.trim()) setAppVersion(v.trim());
        })
        .catch(() => {});
    }
    return () => {
      cancelled = true;
    };
  }, []);

  // Cache info when Advanced tab opens
  useEffect(() => {
    if (activeSection !== 'advanced' || !props.api) return;
    let cancelled = false;
    void props.api
      .getSystemCache()
      .then(info => {
        if (!cancelled) setCacheInfo(info);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [activeSection, props.api]);

  // Cleanup download timer
  useEffect(() => {
    return () => {
      if (downloadTimerRef.current) clearInterval(downloadTimerRef.current);
    };
  }, []);

  // Installed fonts catalog
  useEffect(() => {
    if (!props.api || typeof props.api.fontCatalog !== 'function') return;
    let alive = true;
    void props.api
      .fontCatalog()
      .then(catalog => {
        if (!alive || !Array.isArray(catalog?.fonts)) return;
        const families = catalog.fonts
          .filter(entry => entry.status !== 'Missing' && entry.family?.trim())
          .map(entry => entry.family.trim());
        if (families.length > 0) setCatalogFonts(families);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [props.api]);

  // Translation capabilities from backend
  useEffect(() => {
    if (!props.api) return;
    let alive = true;
    void props.api
      .get<TranslationSettings>('/v1/translation/capabilities')
      .then(info => {
        if (!alive) return;
        setConfigInfo(info);
        if (info.configured) {
          setApiKeyStatus({ state: 'connected', latencyMs: info.latencyMs ?? 0 });
        } else {
          setApiKeyStatus({ state: 'empty' });
        }
        if (userEditedTranslateRef.current) return;
        if (Array.isArray(info.availableModels) && info.availableModels.length > 0) {
          setDiscoveredModels(info.availableModels);
        }
        const normalizedProvider = normalizeProvider(info.providerName);
        const normalizedLang = info.langPair?.toUpperCase().endsWith('EN') ? 'JA → EN' : 'JA → ID';
        const hydrate = (prev: AtelierSettings): AtelierSettings => {
          const builtinList = prev.translate.presets?.length ? prev.translate.presets : FALLBACK_PRESETS;
          let nextPresetId = prev.translate.activePresetId || builtinList[0].id;
          let nextCustomPrompt = prev.translate.customPrompt ?? '';
          const serverPreset = (info.promptPreset || '').trim();
          const serverCustom = (info.customPrompt || '').trim();
          const serverStyle = (info.style || '').trim();
          if (serverPreset === 'custom') {
            nextPresetId = 'custom';
            nextCustomPrompt = info.customPrompt ?? info.style ?? nextCustomPrompt;
          } else if (serverPreset && builtinList.some(item => item.id === serverPreset)) {
            nextPresetId = serverPreset;
            if (serverCustom) nextCustomPrompt = info.customPrompt ?? nextCustomPrompt;
          } else if (serverStyle) {
            const matchedPreset = builtinList.find(item => item.prompt.trim() === serverStyle);
            if (matchedPreset) {
              nextPresetId = matchedPreset.id;
            } else {
              nextPresetId = 'custom';
              nextCustomPrompt = serverStyle;
            }
          } else if (serverCustom) {
            nextCustomPrompt = info.customPrompt ?? nextCustomPrompt;
          }
          return {
            ...prev,
            translate: {
              ...prev.translate,
              providerName: normalizedProvider,
              langPair: normalizedLang,
              model: info.model ? cleanModelId(info.model) : prev.translate.model,
              activePresetId: nextPresetId,
              customPrompt: nextCustomPrompt,
            },
          };
        };
        setDraft(hydrate);
        setBaseline(hydrate);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [props.api]);

  // Shared hardware telemetry & DirectML prefs (used identically by Tab 2 & Tab 6)
  useEffect(() => {
    let alive = true;
    void fetchSystemTelemetry(props.api)
      .then(data => {
        if (alive) setTelemetry(data);
      })
      .catch(() => {});
    if (props.api) {
      void props.api
        .getEnginePrefs()
        .then(info => {
          if (alive) setEnginePrefs(info);
        })
        .catch(() => {});
    }
    return () => {
      alive = false;
    };
  }, [props.api]);

  const activeProvider: SupportedProvider = normalizeProvider(draft.translate.providerName);
  const curatedModels = MODEL_CHOICES[activeProvider] ?? MODEL_CHOICES.gemini;
  const liveModels = discoveredModels.length > 0 ? discoveredModels : curatedModels;
  const cleanSelectedModel = cleanModelId(draft.translate.model) || curatedModels[0];
  const selectModelIds =
    cleanSelectedModel && !liveModels.includes(cleanSelectedModel)
      ? [cleanSelectedModel, ...liveModels]
      : liveModels;

  const builtinPresets = draft.translate.presets?.length ? draft.translate.presets : FALLBACK_PRESETS;
  const rawPresetId = draft.translate.activePresetId || builtinPresets[0].id;
  const isCustomPrompt = rawPresetId === 'custom';
  const selectedPreset = builtinPresets.find(item => item.id === rawPresetId) ?? builtinPresets[0];
  const activePresetId = isCustomPrompt ? 'custom' : selectedPreset.id;
  const customPrompt = draft.translate.customPrompt ?? '';
  const effectiveStyle = (isCustomPrompt ? customPrompt : selectedPreset?.prompt ?? '').trim();

  const savedProviderMatches =
    Boolean(configInfo?.configured) && normalizeProvider(configInfo?.providerName) === activeProvider;
  const trimmedKeyInput = apiKeyInput.trim();
  const hasUnsavedKeyInput = Boolean(trimmedKeyInput) || (keyDirty && savedProviderMatches && !trimmedKeyInput);
  const hasKeyAvailable = Boolean(trimmedKeyInput) || (savedProviderMatches && !keyDirty);
  const showingSavedMask = savedProviderMatches && !editingKey && !apiKeyInput && !keyDirty;

  const effectiveApiKeyStatus: ApiKeyStatus = useMemo(() => {
    if (apiKeyStatus.state === 'testing' || apiKeyStatus.state === 'error') {
      return apiKeyStatus;
    }
    if (apiKeyStatus.state === 'untested') {
      return apiKeyStatus;
    }
    if (trimmedKeyInput) {
      if (apiKeyStatus.state === 'connected' && verifiedForKey === trimmedKeyInput) {
        return apiKeyStatus;
      }
      return { state: 'untested' };
    }
    if (!keyDirty && savedProviderMatches && apiKeyStatus.state === 'connected') {
      return apiKeyStatus;
    }
    return { state: 'empty' };
  }, [apiKeyStatus, trimmedKeyInput, verifiedForKey, keyDirty, savedProviderMatches]);

  const availableFonts = useMemo(() => {
    const merged: string[] = [];
    const customSet = new Set((draft.typography.customFonts ?? []).map(f => f.trim().toLowerCase()));
    const catalogSet = new Set(catalogFonts.map(f => f.trim().toLowerCase()));
    const isInstalled = (name: string) => {
      const lower = name.trim().toLowerCase();
      return customSet.has(lower) || catalogSet.has(lower) || isFontAvailableInRuntime(name);
    };
    const pushUnique = (name: string | undefined, requireInstalled: boolean) => {
      const clean = (name || '').trim();
      if (!clean) return;
      if (requireInstalled && !isInstalled(clean)) return;
      if (!merged.some(item => item.toLowerCase() === clean.toLowerCase())) {
        merged.push(clean);
      }
    };
    for (const f of draft.typography.customFonts ?? []) pushUnique(f, false);
    for (const f of catalogFonts) pushUnique(f, false);
    for (const f of CANDIDATE_FONTS) pushUnique(f, true);
    if (merged.length === 0) {
      merged.push('Segoe UI', 'Arial');
    }
    return merged;
  }, [draft.typography.customFonts, catalogFonts]);

  const effectiveDefaultFont = useMemo(() => {
    const saved = draft.typography.defaultFont?.trim();
    if (saved && availableFonts.some(f => f.toLowerCase() === saved.toLowerCase())) {
      return saved;
    }
    return availableFonts[0] ?? 'Segoe UI';
  }, [draft.typography.defaultFont, availableFonts]);

  const presetFontsMap = useMemo<Record<1 | 2 | 3 | 4 | 5, string>>(() => {
    const raw: Record<1 | 2 | 3 | 4 | 5, string> = {
      ...DEFAULT_PRESET_FONTS,
      ...(draft.typography.presetFonts ?? {}),
    };
    const isAvailable = (name: string) =>
      availableFonts.some(f => f.toLowerCase() === name.trim().toLowerCase());
    const fallbacks = [...availableFonts, 'Segoe UI', 'Arial'];
    const slots = [1, 2, 3, 4, 5] as const;
    const used = new Set<string>();
    // Reserve already-installed preset fonts first so fallback slots never duplicate them
    for (const s of slots) {
      if (isAvailable(raw[s])) {
        used.add(raw[s].trim().toLowerCase());
      }
    }
    const pickFallback = (preferred: string, slotIdx: number): string => {
      if (isAvailable(preferred)) return preferred;
      const nextDistinct = fallbacks.find(f => !used.has(f.toLowerCase()));
      const chosen = nextDistinct ?? fallbacks[slotIdx % fallbacks.length] ?? 'Segoe UI';
      used.add(chosen.toLowerCase());
      return chosen;
    };
    return {
      1: pickFallback(raw[1], 0),
      2: pickFallback(raw[2], 1),
      3: pickFallback(raw[3], 2),
      4: pickFallback(raw[4], 3),
      5: pickFallback(raw[5], 4),
    };
  }, [draft.typography.presetFonts, availableFonts]);

  const dirtyCount = useMemo(
    () => countSettingsDiff(baseline, draft, hasUnsavedKeyInput, extraInstalledModels.length),
    [baseline, draft, hasUnsavedKeyInput, extraInstalledModels.length],
  );

  const isModelInstalled = (spec: ManageableModelSpec): boolean => {
    if (extraInstalledModels.includes(spec.id)) return true;
    if (spec.telemetryKey && telemetry?.engines) {
      return telemetry.engines[spec.telemetryKey] === 'ready';
    }
    return spec.defaultInstalled;
  };

  const installedModelCount = MANAGEABLE_MODELS.filter(isModelInstalled).length;

  const deviceStatus = useMemo<SharedDeviceStatus>(() => {
    const gpuDetected = Boolean(
      telemetry?.gpu &&
        telemetry.gpu.mode &&
        !/cpu/i.test(telemetry.gpu.mode) &&
        (telemetry.gpu.vramTotalGb > 0 || /cuda|directml|gpu|rocm|metal/i.test(telemetry.gpu.mode)),
    );
    const gpuTitle = gpuDetected && telemetry?.gpu
      ? (telemetry.gpu.shortName || telemetry.gpu.name || 'GPU terdeteksi')
      : 'CPU lokal';
    const gpuDetail = gpuDetected && telemetry?.gpu
      ? (telemetry.gpu.vramTotalGb > 0 ? `${telemetry.gpu.vramTotalGb.toFixed(1)} GB VRAM` : 'GPU aktif')
      : 'Tanpa GPU akselerasi';

    const directmlActive = enginePrefs.executionProvider !== 'cpu' && enginePrefs.directmlAvailable && gpuDetected;
    const directmlTitle =
      enginePrefs.executionProvider === 'cpu'
        ? 'Mode CPU'
        : directmlActive
          ? 'Aktif'
          : enginePrefs.directmlAvailable
            ? 'Siap'
            : 'Tidak tersedia';

    const aiLocalSummary =
      enginePrefs.executionProvider === 'cpu'
        ? 'ONNX · CPU saja'
        : gpuDetected
          ? 'ONNX · DirectML (GPU)'
          : 'ONNX · CPU lokal';

    return {
      gpuDetected,
      gpuTitle,
      gpuDetail,
      directmlTitle,
      directmlDetail: enginePrefs.activeProvider,
      installedModelCount,
      totalModelCount: MANAGEABLE_MODELS.length,
      aiLocalSummary,
    };
  }, [telemetry, enginePrefs, installedModelCount]);

  const activeDetectionLabel =
    (DETECTION_ENGINES.find(e => e.id === draft.bubbleOcr.detectionModel) ?? DETECTION_ENGINES[0]).label;

  const switchSection = (nextSection: SettingsSectionId) => {
    setActiveSection(nextSection);
    if (bodyRef.current) {
      bodyRef.current.scrollTop = 0;
    }
  };

  const handleNavKeyDown = (event: ReactKeyboardEvent<HTMLButtonElement>, idx: number) => {
    let targetIdx: number | null = null;
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      targetIdx = (idx + 1) % NAV_ITEMS.length;
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      targetIdx = (idx - 1 + NAV_ITEMS.length) % NAV_ITEMS.length;
    } else if (event.key === 'Home') {
      event.preventDefault();
      targetIdx = 0;
    } else if (event.key === 'End') {
      event.preventDefault();
      targetIdx = NAV_ITEMS.length - 1;
    }
    if (targetIdx !== null) {
      switchSection(NAV_ITEMS[targetIdx].id);
      navBtnRefs.current[targetIdx]?.focus();
    }
  };

  // --- Existing Backend & State Handlers (logic preserved intact) ---

  const handleSetExecutionProvider = async (next: 'auto' | 'cpu') => {
    if (!props.api || enginePrefsBusy || enginePrefs.executionProvider === next) return;
    setEnginePrefsBusy(true);
    try {
      const updated = await props.api.setEnginePrefs(next);
      setEnginePrefs(updated);
      Toast.info(
        next === 'cpu' ? 'Akselerasi beralih ke CPU saja' : 'Akselerasi diatur ke Otomatis (GPU)',
      );
    } catch {
      Toast.error('Gagal mengubah mode akselerasi');
    } finally {
      setEnginePrefsBusy(false);
    }
  };

  const handleDownloadModel = (spec: ManageableModelSpec) => {
    if (downloadingModelId) return;
    setDownloadingModelId(spec.id);
    setDownloadProgress(12);
    if (downloadTimerRef.current) clearInterval(downloadTimerRef.current);
    let pct = 12;
    downloadTimerRef.current = setInterval(() => {
      pct = Math.min(100, pct + 22);
      setDownloadProgress(pct);
      if (pct >= 100) {
        if (downloadTimerRef.current) clearInterval(downloadTimerRef.current);
        downloadTimerRef.current = null;
        setDownloadingModelId(null);
        setDownloadProgress(0);
        setExtraInstalledModels(prev => (prev.includes(spec.id) ? prev : [...prev, spec.id]));
      }
    }, 120);
  };

  const handleAddFontFiles = async (fileList: FileList | null) => {
    if (!fileList || fileList.length === 0) return;
    const addedNames: string[] = [];
    for (const file of Array.from(fileList)) {
      if (!/\.(ttf|otf)$/i.test(file.name)) continue;
      const family = file.name.replace(/\.(ttf|otf)$/i, '').replace(/[_-]+/g, ' ').trim();
      if (!family) continue;
      try {
        if (typeof FontFace !== 'undefined' && typeof window !== 'undefined' && window.document?.fonts) {
          const buffer = await file.arrayBuffer();
          const face = new FontFace(family, buffer);
          const loaded = await face.load();
          window.document.fonts.add(loaded);
          fontAvailabilityCache.set(family.toLowerCase(), true);
        }
      } catch {
        // Keep font entry selectable even if browser preview loading fails
      }
      addedNames.push(family);
    }
    if (addedNames.length > 0) {
      setDraft(prev => {
        const existing = prev.typography.customFonts ?? [];
        const merged = [...existing];
        for (const name of addedNames) {
          if (!merged.some(item => item.toLowerCase() === name.toLowerCase())) {
            merged.push(name);
          }
        }
        return {
          ...prev,
          typography: {
            ...prev.typography,
            defaultFont: addedNames[0],
            customFonts: merged,
          },
        };
      });
      Toast.success(`${addedNames.length} font ditambahkan`, addedNames.join(', '));
    }
    if (fontFileInputRef.current) fontFileInputRef.current.value = '';
  };

  const handleProviderChange = (nextProvider: SupportedProvider) => {
    if (nextProvider === activeProvider) return;
    userEditedTranslateRef.current = true;
    const fallbackModel = (MODEL_CHOICES[nextProvider] ?? MODEL_CHOICES.gemini)[0];
    setDiscoveredModels([]);
    setVerifiedForKey(null);
    setEditingKey(false);
    setKeyDirty(false);
    setShowKey(false);
    setApiKeyInput('');
    setSampleOutput(null);
    setSampleError(null);
    // Reset test status whenever provider changes
    setApiKeyStatus({ state: 'untested' });
    setDraft(prev => ({
      ...prev,
      translate: {
        ...prev.translate,
        providerName: nextProvider,
        model: fallbackModel,
      },
    }));
  };

  const handleKeyChange = (raw: string) => {
    userEditedTranslateRef.current = true;
    setEditingKey(true);
    setKeyDirty(true);
    setApiKeyInput(raw);
    setVerifiedForKey(null);
    // Reset test status whenever API key changes
    setApiKeyStatus(raw.trim() ? { state: 'untested' } : { state: 'empty' });
    const sig = detectKeySignature(raw);
    if (sig === 'gemini' && activeProvider !== 'gemini') {
      setDraft(prev => ({
        ...prev,
        translate: { ...prev.translate, providerName: 'gemini', model: MODEL_CHOICES.gemini[0] },
      }));
    } else if (sig === 'openai' && activeProvider === 'gemini') {
      setDraft(prev => ({
        ...prev,
        translate: { ...prev.translate, providerName: 'openai', model: MODEL_CHOICES.openai[0] },
      }));
    }
  };

  const handleModelChange = (nextModel: string) => {
    userEditedTranslateRef.current = true;
    setVerifiedForKey(null);
    // Reset test status whenever model changes
    setApiKeyStatus(hasKeyAvailable ? { state: 'untested' } : { state: 'empty' });
    setDraft(prev => ({
      ...prev,
      translate: {
        ...prev.translate,
        model: nextModel,
        autoPickCheapest: false,
        modelStrategy: 'manual',
      },
    }));
  };

  const runTest = async () => {
    if (!props.api) {
      setApiKeyStatus({ state: 'error', reason: 'Engine offline' });
      return;
    }
    const trimmedKey = apiKeyInput.trim();
    if (!trimmedKey && !savedProviderMatches) {
      setApiKeyStatus({ state: 'empty' });
      return;
    }
    const sig = trimmedKey ? detectKeySignature(trimmedKey) : null;
    const targetProvider: SupportedProvider =
      sig === 'gemini'
        ? 'gemini'
        : sig === 'openai' && activeProvider === 'gemini'
          ? 'openai'
          : activeProvider;
    const seq = ++verifySeqRef.current;
    setApiKeyStatus({ state: 'testing' });
    try {
      const result = await props.api.post<{
        ok: boolean;
        latencyMs?: number;
        model?: string;
        endpointModel?: string;
        availableModels?: string[];
        modelAdjusted?: boolean;
      }>('/v1/translation/test', {
        providerName: targetProvider,
        langPair: draft.translate.langPair,
        model: cleanSelectedModel,
        style: effectiveStyle,
        ...(trimmedKey ? { key: trimmedKey } : {}),
        preferCheapest: Boolean(trimmedKey) && draft.translate.modelStrategy !== 'manual',
      });
      if (seq !== verifySeqRef.current) return;
      const models = Array.isArray(result.availableModels) ? result.availableModels : [];
      if (models.length > 0) setDiscoveredModels(models);
      const resolvedModel = cleanModelId(result.model || cleanSelectedModel);
      setDraft(prev => ({
        ...prev,
        translate: {
          ...prev.translate,
          providerName: targetProvider,
          model: resolvedModel,
        },
      }));
      setVerifiedForKey(trimmedKey || '__saved__');
      setApiKeyStatus({ state: 'connected', latencyMs: result.latencyMs ?? 1 });
    } catch (reason) {
      if (seq !== verifySeqRef.current) return;
      const msg = reason instanceof Error ? reason.message : 'Verifikasi gagal';
      setApiKeyStatus({ state: 'error', reason: formatTestErrorBadge(msg) });
    }
  };

  const handleRunSamplePreview = async () => {
    const query = sampleInput.trim();
    if (!query || sampleLoading) return;
    setSampleError(null);
    if (!props.api || !hasKeyAvailable) {
      setSampleOutput(samplePreviewForPreset(activePresetId, draft.translate.langPair));
      return;
    }
    setSampleLoading(true);
    try {
      const res = await props.api.post<{ ok: boolean; translated?: string; latencyMs?: number }>(
        '/v1/translation/preview-line',
        {
          text: query,
          providerName: activeProvider,
          langPair: draft.translate.langPair,
          model: cleanSelectedModel,
          style: effectiveStyle,
          ...(trimmedKeyInput ? { key: trimmedKeyInput } : {}),
        },
      );
      if (res.translated) {
        setSampleOutput(res.translated);
      }
      if (typeof res.latencyMs === 'number' && res.latencyMs > 0) {
        setVerifiedForKey(trimmedKeyInput || '__saved__');
        setApiKeyStatus({ state: 'connected', latencyMs: res.latencyMs });
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'Gagal menerjemahkan sampel';
      setSampleError(formatTestErrorBadge(msg));
    } finally {
      setSampleLoading(false);
    }
  };

  const handleClearKey = async () => {
    if (!props.api) {
      setApiKeyInput('');
      setEditingKey(true);
      setApiKeyStatus({ state: 'empty' });
      return;
    }
    setSaving(true);
    try {
      const next = await props.api.post<TranslationSettings>('/v1/translation/settings', { clear: true });
      setConfigInfo(next);
      setApiKeyInput('');
      setEditingKey(false);
      setKeyDirty(false);
      setShowKey(false);
      setDiscoveredModels([]);
      setVerifiedForKey(null);
      setApiKeyStatus({ state: 'empty' });
      Toast.info('API key dihapus');
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'Gagal menghapus key';
      setApiKeyStatus({ state: 'error', reason: formatTestErrorBadge(msg) });
    } finally {
      setSaving(false);
    }
  };

  const handleCopyKey = () => {
    const valueToCopy = apiKeyInput.trim() || configInfo?.keyPreview || '';
    if (!valueToCopy) return;
    void navigator.clipboard?.writeText(valueToCopy).catch(() => {});
    Toast.success('API key disalin');
  };

  const handleReplaceKey = () => {
    setEditingKey(true);
    setKeyDirty(true);
    setApiKeyInput('');
    setVerifiedForKey(null);
    setApiKeyStatus({ state: 'empty' });
    requestAnimationFrame(() => keyInputRef.current?.focus());
  };

  const handlePickFolder = async () => {
    const picked = await pickExportDirectory(draft.appearance.exportFolder);
    if (picked) {
      setDraft(prev => ({
        ...prev,
        appearance: { ...prev.appearance, exportFolder: picked },
      }));
    }
  };

  const handleClearCacheConfirmed = async () => {
    if (!props.api || cacheBusy) return;
    setCacheBusy(true);
    try {
      const res = await props.api.clearSystemCache();
      setCacheInfo(prev => ({
        recentImportsBytes: res.recentImportsBytes,
        recentImportsCount: 0,
        autosaveBytes: res.autosaveBytes,
        autosaveCount: res.autosaveBytes > 0 ? 1 : 0,
        totalBytes: res.totalBytes,
        cacheDir: prev?.cacheDir ?? '',
      }));
      setConfirmAction(null);
      Toast.success(
        res.freedBytes > 0 ? 'Cache lokal dibersihkan' : 'Cache sudah kosong',
        res.freedBytes > 0
          ? `Dibebaskan ${formatCacheBytes(res.freedBytes)} (${res.removedEntries} item)`
          : undefined,
      );
    } catch {
      setConfirmAction(null);
      Toast.error('Gagal membersihkan cache lokal');
    } finally {
      setCacheBusy(false);
    }
  };

  const handleSave = async () => {
    if (saving || dirtyCount === 0) return;
    setSaving(true);
    try {
      const nextSettings: AtelierSettings = {
        ...draft,
        translate: {
          ...draft.translate,
          providerName: activeProvider,
          model: cleanSelectedModel,
          activePresetId,
          customPrompt,
          presets: builtinPresets,
        },
      };
      const nextDetectionMode: DetectionMode =
        nextSettings.bubbleOcr.detectionModel === 'ogkalu' ? 'text' : 'bubble';

      if (props.api) {
        const savedProvider = normalizeProvider(configInfo?.providerName);
        const sameProvider = savedProvider === activeProvider;
        if (!trimmedKeyInput && configInfo?.configured && !sameProvider) {
          setApiKeyStatus({
            state: 'error',
            reason: `Isi API key ${activeProvider} dulu`,
          });
          return;
        }
        const shouldSendToBackend = Boolean(trimmedKeyInput) || (Boolean(configInfo?.configured) && sameProvider);
        if (shouldSendToBackend) {
          const alreadyVerified = verifiedForKey === (trimmedKeyInput || '__saved__');
          const res = await props.api.post<TranslationSettings>('/v1/translation/settings', {
            providerName: activeProvider,
            langPair: nextSettings.translate.langPair,
            translationMode: 'per_page',
            rememberKey: true,
            autoPickCheapest: nextSettings.translate.autoPickCheapest,
            modelStrategy: nextSettings.translate.modelStrategy,
            model: cleanSelectedModel,
            style: effectiveStyle,
            promptPreset: activePresetId,
            customPrompt,
            ...(trimmedKeyInput ? { key: trimmedKeyInput } : {}),
            skipVerify: (alreadyVerified || !trimmedKeyInput) && sameProvider,
            discoverModels: Boolean(trimmedKeyInput) && !alreadyVerified,
            preferCheapest:
              Boolean(trimmedKeyInput) &&
              !alreadyVerified &&
              nextSettings.translate.modelStrategy !== 'manual',
          });
          setConfigInfo(res);
          if (res.model) {
            nextSettings.translate.model = cleanModelId(res.model);
          }
          setApiKeyStatus({ state: 'connected', latencyMs: res.latencyMs ?? 0 });
        }
      }

      if (props.provider !== nextSettings.bubbleOcr.detectionModel) {
        props.onProvider(nextSettings.bubbleOcr.detectionModel);
      }
      if (props.detectionMode !== nextDetectionMode) {
        props.onDetectionMode(nextDetectionMode);
      }
      if (nextSettings.appearance.defaultExportFormat === 'png' && props.exportFormat !== 'png') {
        props.onExportFormat('png');
      }
      if (typeof window !== 'undefined' && window.document?.documentElement) {
        window.document.documentElement.dataset.theme = 'sumi-dark';
      }

      saveAtelierSettings(nextSettings);
      setBaseline(nextSettings);
      setDraft(nextSettings);
      setApiKeyInput('');
      setEditingKey(false);
      setKeyDirty(false);
      setExtraInstalledModels([]);
      props.onAtelierSettingsApplied?.(nextSettings);
      Toast.success('Pengaturan tersimpan');
      props.onClose();
    } catch (reason) {
      const msg = reason instanceof Error ? reason.message : 'Gagal menyimpan pengaturan';
      setApiKeyStatus({ state: 'error', reason: formatTestErrorBadge(msg) });
    } finally {
      setSaving(false);
    }
  };

  const handleSaveRef = useRef(handleSave);
  handleSaveRef.current = handleSave;
  const activeSubDialogRef = useRef(activeSubDialog);
  activeSubDialogRef.current = activeSubDialog;
  const confirmActionRef = useRef(confirmAction);
  confirmActionRef.current = confirmAction;

  // Global Ctrl+Enter saves main Settings dialog when dirty & no sub-dialog is open
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (activeSubDialogRef.current || confirmActionRef.current) return;
      if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') {
        event.preventDefault();
        event.stopPropagation();
        void handleSaveRef.current();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, []);

  const handleRequestClose = () => {
    if (saving) return;
    if (dirtyCount > 0) {
      setConfirmAction('discard');
      return;
    }
    props.onClose();
  };

  const handleShortcutsChange = (nextBindings: Record<string, string>) => {
    const apply = (prev: AtelierSettings): AtelierSettings => ({
      ...prev,
      shortcuts: {
        ...prev.shortcuts,
        approveNext: nextBindings['approve-next'] ?? prev.shortcuts.approveNext,
        healingBrush: nextBindings['heal-brush'] ?? prev.shortcuts.healingBrush,
        rectRepair: nextBindings['manual-rect'] ?? prev.shortcuts.rectRepair,
        restoreBrush: nextBindings['touchup-brush'] ?? prev.shortcuts.restoreBrush,
        peekRaw: nextBindings['peek-raw'] ?? prev.shortcuts.peekRaw,
        bindings: nextBindings,
      },
    });
    const persisted = apply(draft);
    setDraft(persisted);
    setBaseline(prev => apply(prev));
    saveAtelierSettings(persisted);
  };

  const activeNavMeta = NAV_ITEMS.find(item => item.id === activeSection) ?? NAV_ITEMS[0];
  const isAboutCleanFooter = activeSection === 'about' && dirtyCount === 0;

  const renderNavIcon = (id: SettingsSectionId) => {
    switch (id) {
      case 'translation':
        return <Languages size={17} strokeWidth={1.7} aria-hidden="true" />;
      case 'engine':
        return <Cpu size={17} strokeWidth={1.7} aria-hidden="true" />;
      case 'fonts':
        return <Type size={17} strokeWidth={1.7} aria-hidden="true" />;
      case 'display':
        return <FolderCog size={17} strokeWidth={1.7} aria-hidden="true" />;
      case 'advanced':
        return <SlidersHorizontal size={17} strokeWidth={1.7} aria-hidden="true" />;
      case 'about':
        return <Info size={17} strokeWidth={1.7} aria-hidden="true" />;
    }
  };

  return (
    <ModalFrame
      title="Pengaturan"
      ariaLabelledBy="ys-set-dialog-title"
      skipAutoFocus={resolvedInitialSection !== 'translation'}
      onClose={handleRequestClose}
      className="atelier-settings-modal"
    >
      <div className="ys-settings-dialog" data-settings-dialog="v4">
        {/* LEFT SIDEBAR (220px; <760px collapses to icon rail with tooltips) */}
        <aside className="ys-set-sidebar" aria-label="Kategori pengaturan">
          <div className="ys-set-brand">
            <MangaCleanLogo size={22} />
            <div className="ys-set-brand-text">
              <h2 id="ys-set-dialog-title" className="ys-set-brand-title">
                Pengaturan
              </h2>
              <span className="ys-set-brand-ver">v{appVersion}</span>
            </div>
          </div>

          <nav
            className="ys-set-nav"
            role="tablist"
            aria-orientation="vertical"
            aria-label="Navigasi tab pengaturan"
          >
            {NAV_ITEMS.map((item, idx) => {
              const active = activeSection === item.id;
              return (
                <button
                  key={item.id}
                  ref={el => {
                    navBtnRefs.current[idx] = el;
                  }}
                  type="button"
                  role="tab"
                  id={`ys-tab-${item.id}`}
                  aria-selected={active}
                  aria-controls={`ys-panel-${item.id}`}
                  aria-label={item.label}
                  title={item.label}
                  data-tooltip={item.label}
                  tabIndex={active ? 0 : -1}
                  className={`ys-set-nav-item ${active ? 'is-active' : ''}`.trim()}
                  onClick={() => switchSection(item.id)}
                  onKeyDown={event => handleNavKeyDown(event, idx)}
                >
                  <span className="ys-set-nav-icon">{renderNavIcon(item.id)}</span>
                  <span className="ys-set-nav-label">{item.label}</span>
                </button>
              );
            })}
          </nav>
        </aside>

        {/* RIGHT CONTENT COLUMN */}
        <div className="ys-set-main">
          {/* STICKY HEADER */}
          <header className="ys-set-header">
            <div className="ys-set-header-copy">
              <h3 className="ys-set-header-title">{activeNavMeta.label}</h3>
            </div>
            <Button
              variant="ghost"
              iconOnly
              aria-label="Tutup Pengaturan"
              onClick={handleRequestClose}
            >
              <X size={18} strokeWidth={1.75} aria-hidden="true" />
            </Button>
          </header>

          {/* SCROLLABLE TAB BODY (padding-bottom: 24px) */}
          <div className="ys-set-body" ref={bodyRef}>
            <div
              id="ys-panel-translation"
              role="tabpanel"
              aria-labelledby="ys-tab-translation"
              hidden={activeSection !== 'translation'}
              className="ys-set-panel"
            >
              <TranslationTab
                activeProvider={activeProvider}
                onProviderChange={handleProviderChange}
                apiKeyInput={apiKeyInput}
                showingSavedMask={showingSavedMask}
                showKey={showKey}
                onToggleShowKey={() => setShowKey(prev => !prev)}
                configInfo={configInfo}
                hasKeyAvailable={hasKeyAvailable}
                effectiveApiKeyStatus={effectiveApiKeyStatus}
                keyInputRef={keyInputRef}
                needsAutoFocusKey={
                  resolvedInitialSection === 'translation' && (Boolean(props.needsGeminiKey) || !hasKeyAvailable)
                }
                saving={saving}
                onKeyFocus={() => {
                  if (showingSavedMask) {
                    setEditingKey(true);
                    setApiKeyInput('');
                  }
                }}
                onKeyBlur={() => {
                  if (!apiKeyInput && !keyDirty && savedProviderMatches) {
                    setEditingKey(false);
                  }
                }}
                onKeyChange={handleKeyChange}
                onRunTest={() => void runTest()}
                onCopyKey={handleCopyKey}
                onReplaceKey={handleReplaceKey}
                onClearKey={() => void handleClearKey()}
                selectModelIds={selectModelIds}
                cleanSelectedModel={cleanSelectedModel}
                onModelChange={handleModelChange}
                langPair={draft.translate.langPair}
                onLangPairChange={nextLang => {
                  userEditedTranslateRef.current = true;
                  setSampleOutput(null);
                  setDraft(prev => ({
                    ...prev,
                    translate: { ...prev.translate, langPair: nextLang },
                  }));
                }}
                builtinPresets={builtinPresets}
                activePresetId={activePresetId}
                onPresetChange={nextId => {
                  userEditedTranslateRef.current = true;
                  setSampleOutput(null);
                  if (nextId === 'custom') {
                    setDraft(prev => ({
                      ...prev,
                      translate: {
                        ...prev.translate,
                        activePresetId: 'custom',
                        customPrompt: prev.translate.customPrompt.trim() || selectedPreset.prompt,
                      },
                    }));
                  } else {
                    setDraft(prev => ({
                      ...prev,
                      translate: { ...prev.translate, activePresetId: nextId },
                    }));
                  }
                }}
                onOpenPromptEditor={() => setActiveSubDialog('prompt')}
                sampleInput={sampleInput}
                onSampleInputChange={val => {
                  setSampleInput(val);
                  if (sampleError) setSampleError(null);
                }}
                sampleOutput={sampleOutput}
                sampleLoading={sampleLoading}
                sampleError={sampleError}
                onRunSample={() => void handleRunSamplePreview()}
              />
            </div>

            <div
              id="ys-panel-engine"
              role="tabpanel"
              aria-labelledby="ys-tab-engine"
              hidden={activeSection !== 'engine'}
              className="ys-set-panel"
            >
              <EngineTab
                deviceStatus={deviceStatus}
                detectionModel={draft.bubbleOcr.detectionModel}
                onDetectionModelChange={nextModel =>
                  setDraft(prev => ({
                    ...prev,
                    bubbleOcr: { ...prev.bubbleOcr, detectionModel: nextModel },
                  }))
                }
                inpaintingEngine={draft.inpainting.defaultEngine}
                onInpaintingEngineChange={nextEng =>
                  setDraft(prev => ({
                    ...prev,
                    inpainting: { ...prev.inpainting, defaultEngine: nextEng },
                  }))
                }
                executionProvider={enginePrefs.executionProvider}
                enginePrefsBusy={enginePrefsBusy}
                hasApi={Boolean(props.api)}
                onExecutionProviderChange={next => void handleSetExecutionProvider(next)}
                isModelInstalled={isModelInstalled}
                downloadingModelId={downloadingModelId}
                downloadProgress={downloadProgress}
                onDownloadModel={handleDownloadModel}
              />
            </div>

            <div
              id="ys-panel-fonts"
              role="tabpanel"
              aria-labelledby="ys-tab-fonts"
              hidden={activeSection !== 'fonts'}
              className="ys-set-panel"
            >
              <FontsTab
                defaultFont={effectiveDefaultFont}
                availableFonts={availableFonts}
                presetSlot={draft.typography.defaultPresetSlot}
                presetFontsMap={presetFontsMap}
                fontFileInputRef={fontFileInputRef}
                onDefaultFontChange={nextFont =>
                  setDraft(prev => ({
                    ...prev,
                    typography: { ...prev.typography, defaultFont: nextFont },
                  }))
                }
                onPresetSlotChange={slot =>
                  setDraft(prev => ({
                    ...prev,
                    typography: { ...prev.typography, defaultPresetSlot: slot },
                  }))
                }
                onAddFontFiles={files => void handleAddFontFiles(files)}
              />
            </div>

            <div
              id="ys-panel-display"
              role="tabpanel"
              aria-labelledby="ys-tab-display"
              hidden={activeSection !== 'display'}
              className="ys-set-panel"
            >
              <GeneralExportTab
                appearance={draft.appearance}
                onExportFormatChange={fmt =>
                  setDraft(prev => ({
                    ...prev,
                    appearance: { ...prev.appearance, defaultExportFormat: fmt },
                  }))
                }
                onPickFolder={() => void handlePickFolder()}
                onUiLanguageChange={lang =>
                  setDraft(prev => ({
                    ...prev,
                    appearance: { ...prev.appearance, uiLanguage: lang },
                  }))
                }
                onAutoSaveChange={sec =>
                  setDraft(prev => ({
                    ...prev,
                    appearance: { ...prev.appearance, autoSaveIntervalSec: sec },
                  }))
                }
              />
            </div>

            <div
              id="ys-panel-advanced"
              role="tabpanel"
              aria-labelledby="ys-tab-advanced"
              hidden={activeSection !== 'advanced'}
              className="ys-set-panel"
            >
              <AdvancedTab
                autoFitDefault={draft.typography.autoFitDefault}
                onAutoFitChange={next =>
                  setDraft(prev => ({
                    ...prev,
                    typography: { ...prev.typography, autoFitDefault: next },
                  }))
                }
                onOpenShortcuts={() => setActiveSubDialog('shortcuts')}
                cacheInfo={cacheInfo}
                cacheBusy={cacheBusy}
                hasApi={Boolean(props.api)}
                onRequestClearCache={() => setConfirmAction('clearCache')}
              />
            </div>

            <div
              id="ys-panel-about"
              role="tabpanel"
              aria-labelledby="ys-tab-about"
              hidden={activeSection !== 'about'}
              className="ys-set-panel"
            >
              <AboutTab
                appVersion={appVersion}
                deviceStatus={deviceStatus}
                activeDetectionLabel={activeDetectionLabel}
              />
            </div>
          </div>

          {/* STICKY FOOTER */}
          <footer className="ys-set-footer">
            {isAboutCleanFooter ? (
              <div className="ys-set-footer-actions">
                <Button variant="secondary" onClick={handleRequestClose}>
                  Tutup
                </Button>
              </div>
            ) : (
              <>
                <div
                  className={`ys-set-footer-status ${dirtyCount > 0 ? 'is-dirty' : ''}`.trim()}
                  role="status"
                  aria-live="polite"
                >
                  <span
                    className={`ys-set-footer-dot ${dirtyCount === 0 ? 'is-clean' : ''}`.trim()}
                    aria-hidden="true"
                  />
                  <span>
                    {dirtyCount > 0 ? 'Ada perubahan belum disimpan' : 'Semua perubahan tersimpan'}
                  </span>
                </div>

                <div className="ys-set-footer-actions">
                  <Button variant="ghost" disabled={saving} onClick={handleRequestClose}>
                    <span>Batal</span>
                    <kbd className="ys-kbd">Esc</kbd>
                  </Button>
                  <Button
                    variant="primary"
                    loading={saving}
                    disabled={dirtyCount === 0}
                    onClick={() => void handleSave()}
                  >
                    <span>{saving ? 'Menyimpan...' : 'Simpan'}</span>
                    <kbd className="ys-kbd">Ctrl+↵</kbd>
                  </Button>
                </div>
              </>
            )}
          </footer>
        </div>
      </div>

      {/* CONFIRMATION: Unsaved changes on close */}
      <ConfirmDialog
        open={confirmAction === 'discard'}
        title="Buang perubahan belum disimpan?"
        description="Anda memiliki perubahan pengaturan yang belum disimpan. Jika ditutup sekarang, perubahan tersebut akan hilang."
        confirmLabel="Buang perubahan"
        cancelLabel="Tetap di sini"
        confirmVariant="danger"
        onConfirm={() => {
          setConfirmAction(null);
          props.onClose();
        }}
        onCancel={() => setConfirmAction(null)}
      />

      {/* CONFIRMATION: Clear local cache */}
      <ConfirmDialog
        open={confirmAction === 'clearCache'}
        title="Bersihkan cache lokal?"
        description={`Berkas cache sementara sebesar ${cacheInfo ? formatCacheBytes(cacheInfo.totalBytes) : '0 KB'} akan dihapus. Proyek .yui Anda tidak akan terpengaruh.`}
        confirmLabel="Bersihkan cache"
        cancelLabel="Batal"
        confirmVariant="danger"
        loading={cacheBusy}
        onConfirm={() => void handleClearCacheConfirmed()}
        onCancel={() => setConfirmAction(null)}
      />

      {/* SUB-DIALOG: Editor prompt */}
      {activeSubDialog === 'prompt' && (
        <PromptEditorDialog
          initialPrompt={isCustomPrompt ? customPrompt : selectedPreset.prompt}
          presetDefaultPrompt={selectedPreset.prompt}
          presetName={selectedPreset.name}
          onClose={() => setActiveSubDialog(null)}
          onSave={nextPrompt => {
            userEditedTranslateRef.current = true;
            setSampleOutput(null);
            setDraft(prev => ({
              ...prev,
              translate: {
                ...prev.translate,
                activePresetId: 'custom',
                customPrompt: nextPrompt,
              },
            }));
            setActiveSubDialog(null);
          }}
          onSaveAsPreset={(name, prompt) => {
            userEditedTranslateRef.current = true;
            setSampleOutput(null);
            const newId = `preset-${Date.now()}`;
            const nextPreset: StylePreset = {
              id: newId,
              name,
              sublabel: 'Preset kustom pengguna',
              prompt,
              builtin: false,
            };
            setDraft(prev => ({
              ...prev,
              translate: {
                ...prev.translate,
                activePresetId: newId,
                presets: [...(prev.translate.presets || FALLBACK_PRESETS), nextPreset],
              },
            }));
            setActiveSubDialog(null);
          }}
        />
      )}

      {/* SUB-DIALOG: Atur pintasan */}
      {activeSubDialog === 'shortcuts' && (
        <ShortcutsDialog
          bindings={draft.shortcuts.bindings ?? DEFAULT_SHORTCUT_BINDINGS}
          onChangeBindings={handleShortcutsChange}
          onClose={() => setActiveSubDialog(null)}
        />
      )}
    </ModalFrame>
  );
}
