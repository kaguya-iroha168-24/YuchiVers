import { useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { getVersion } from '@tauri-apps/api/app';
import {
  AlertTriangle,
  ArrowRight,
  Check,
  ChevronDown,
  Copy,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FileArchive,
  FileText,
  Layers,
  Loader2,
  MoreHorizontal,
  Pencil,
  RefreshCw,
  Search,
  SlidersHorizontal,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import { fetchSystemTelemetry, openExternalUrl, pickExportDirectory, type Api, type DetectionMode, type SystemCacheInfo, type SystemTelemetry } from '../api';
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

export type Density = 'Balanced' | 'Compact' | 'Comfortable';
export type SettingsSectionId = 'translation' | 'engine' | 'fonts' | 'display' | 'advanced';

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

type SupportedProvider = 'gemini' | 'openai' | 'deepseek';
type OpenPopover = null | 'language' | 'keyMenu' | 'model' | 'prompt' | 'detection' | 'inpainting' | 'uiLanguage' | 'font' | 'autosave';

const AUTO_SAVE_INTERVAL_OPTIONS: ReadonlyArray<{
  value: 0 | 90 | 180 | 300 | 600 | 900 | 1800;
  label: string;
}> = [
  { value: 0, label: 'Off' },
  { value: 90, label: 'Every 90 sec' },
  { value: 180, label: 'Every 3 min' },
  { value: 300, label: 'Every 5 min' },
  { value: 600, label: 'Every 10 min' },
  { value: 900, label: 'Every 15 min' },
  { value: 1800, label: 'Every 30 min' },
];

const FALLBACK_APP_VERSION = '1.5.1';

const APP_CHANGELOG: ReadonlyArray<{ version: string; summary: string; items: string[] }> = [
  {
    version: '1.5.1',
    summary: 'Lasso Bubble adjustable, kotak deteksi tajam, pan/zoom 60–144 FPS, pindah page instan, & Pages ala studio',
    items: [
      'Alat Lasso (L) kini membuat kotak penanda "Bubble ke-2" yang bisa diatur panjang/lebarnya dulu dengan 8 handle sebelum dibersihkan via tombol khusus Hapus Isi Lasso (H), tetap aktif untuk Translate/Typeset, dan otomatis dipertahankan saat Detect ulang.',
      'Upgrade visual kotak deteksi tajam berhalo kontras ganda, handle bulat/kapsul ala Figma, serta chip ukuran piksel live saat resize.',
      'Performa kanvas lebih ringan & mulus: pan/zoom tergabung ke requestAnimationFrame + GPU translate3d pada overlay, cache JPEG di memori Rust untuk pindah halaman instan tanpa jeda & tanpa garis biru, serta dropdown interval Auto-Save (.yui) di Pengaturan.',
      'Redesign panel Pages yang lebih padat, tajam, berindikator aksen kiri, menampilkan nama file asli, badge progres mikro, dan hover-to-preload.',
    ],
  },
  {
    version: '1.5.0',
    summary: 'Detektor custom MajimeV2 + Post-Detection Verification, ShimejiV1, Auto White-Halo, & Synced Restore',
    items: [
      'Upgrade detektor default ke MajimeV2 (YOLO26l 1024px · 3 kelas) dengan Smart Tiling, interpolasi bilinear eksak, dan Post-Detection Verification (DBNet++/OCR + filter nomor halaman) serta opsi ShimejiV1 spesialis speech bubble.',
      'Auto White-Halo Masking + slider Mask Expand (0–12 px) untuk teks bertepi putih di atas screentone, serta kursor cermin sinkron kiri–kanan pada alat Restore.',
      'Split Save (.yui / .yuipack) pada bilah atas dan penguncian DevTools/F12 serta optimasi LTO/strip pada build rilis.',
    ],
  },
  {
    version: '1.4.0',
    summary: 'Checklist QA per halaman, scan sisa teks, tombol Siap Rilis, & slider Before/After di QA',
    items: [
      'Checklist QA otomatis lintas halaman (C7): memeriksa overflow, balon belum diterjemahkan, font hilang/fallback, pemindaian sisa teks mentah di gambar Clean (Ogkalu), serta tombol "Siap Rilis" per halaman maupun seluruh chapter (tersimpan di .yui).',
      'Perbandingan Sebelum/Sesudah dengan slider interaktif (C8) di modal Inspeksi QA 1:1 (Raw ↔ Final & Raw ↔ Clean) untuk mengecek kualitas inpainting secara instan.',
    ],
  },
  {
    version: '1.3.2',
    summary: 'Deteksi otomatis cover volume di Rak Studio',
    items: [
      'Saat membuka chapter di dalam folder volume (mis. Vol 1..Vol 5), YuchiVers otomatis mendeteksi gambar cover/poster di folder volume induk untuk ditampilkan di Rak Studio tanpa mengganggu daftar halaman kerja.',
    ],
  },
  {
    version: '1.3.1',
    summary: 'Cover & thumbnail tajam, QA Lightbox HD + 1:1 Inspector, & perbaikan teks Pengaturan',
    items: [
      'Thumbnail Rak Studio & Page Strip ditingkatkan ke 600px Lanczos3 (JPEG q=88) + auto-refresh cover proyek lama agar tidak lagi blur.',
      'QA Lightbox didesain ulang: kartu portrait penuh tanpa terpotong, pratinjau HD 960px Lanczos3 (Final / Clean / Raw), pengatur kerapatan kolom, dan modal inspeksi 1:1 resolusi penuh.',
      'Perbaikan teks terpotong (…) pada keterangan Engine, dropdown model, Uji kalimat, Lanjutan, dan folder ekspor di dialog Pengaturan.',
    ],
  },
  {
    version: '1.3.0',
    summary: 'Tategaki vertikal, akselerasi GPU DirectML, & paket .yuipack',
    items: [
      'Teks vertikal asli (Tategaki) di Typeset → Advanced: huruf tegak tersusun atas-bawah, kolom kanan-ke-kiri, dan rotasi otomatis tanda baca vertikal (…, —, 「」).',
      'Akselerasi GPU DirectML (DirectX 12) opsional untuk LaMa, Ogkalu, & PP-OCRv4 dengan fallback otomatis ke CPU + toggle di Pengaturan → Engine.',
      'Paket proyek chapter tunggal (.yuipack): kemas semua halaman .yui dalam 1 berkas dan buka langsung lewat File Picker atau Drag & Drop.',
    ],
  },
  {
    version: '1.2.0',
    summary: 'Glosarium per seri & Preset Export Batch',
    items: [
      'Glosarium per seri: daftar nama karakter, istilah, & aturan panggilan otomatis disuntikkan ke Translate API dan Manual Bridge.',
      'Preset Export Batch sekali klik (Rilis Web, Arsip CBZ, Paket Lengkap JPG+CBZ+PSD, atau preset kustom) yang mengikuti rentang halaman.',
    ],
  },
  {
    version: '1.1.0',
    summary: 'Fitur harian & keamanan sesi',
    items: [
      'Autosave otomatis setiap 90 detik & pemulihan sesi jika aplikasi tertutup mendadak.',
      'Panel info ukuran cache & tombol Bersihkan cache di Pengaturan → Lanjutan.',
      'Toggle "Hanya kosong / berubah" di Translate untuk hemat kuota API.',
      'Indikator keyakinan OCR (confidence) pada daftar balon terdeteksi.',
      'Versi dinamis & daftar changelog langsung di Pengaturan.',
    ],
  },
  {
    version: '1.0.3',
    summary: 'Perbaikan inti dari audit menyeluruh',
    items: [
      'Menyamakan hasil Detect 1 halaman & Auto-Clean di mode Shima.',
      'Drag-drop ke strip halaman menambah halaman chapter & terkunci saat sibuk/modal terbuka.',
      'Pembersihan otomatis cache recent_imports lama saat startup.',
      'Dukungan stem ganda (01.jpg.yui / 01.png.yui) & abaikan .yui nyasar di folder gambar.',
      'Manual Bridge melewati tag OCR kosong agar LLM tidak halu.',
    ],
  },
  {
    version: '1.0.2',
    summary: 'Perbaikan deteksi & balon Shima',
    items: [
      'Balon kecil tertutup (seperti えと…) kembali terdeteksi & terhapus di mode Shima.',
      'Pelindung ray-cast 4 arah mencegah kotak deteksi menembus dinding balon.',
      'Label model Bubble Mode dikembalikan menjadi Shima.',
    ],
  },
  {
    version: '1.0.1',
    summary: 'Persistensi .yui chapter & riwayat Beranda',
    items: [
      'Buka folder chapter otomatis memulihkan berkas .yui hasil hapus/edit sebelumnya.',
      'Save (Ctrl+S) menyimpan seluruh halaman yang diubah dalam chapter sekaligus.',
      'Dialog file native Windows & native drag-drop menjaga path asli di Rak Studio.',
    ],
  },
];

function formatCacheBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 KB';
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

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

const PROVIDER_SEGMENTS: ReadonlyArray<{ value: SupportedProvider; label: string }> = [
  { value: 'gemini', label: 'Gemini' },
  { value: 'openai', label: 'OpenAI' },
  { value: 'deepseek', label: 'DeepSeek' },
];

const PROVIDER_KEY_URLS: Record<SupportedProvider, string> = {
  gemini: 'https://aistudio.google.com/apikey',
  openai: 'https://platform.openai.com/api-keys',
  deepseek: 'https://platform.deepseek.com/api_keys',
};

const TARGET_LANGUAGE_OPTIONS: ReadonlyArray<{ value: string; label: string; sublabel: string }> = [
  { value: 'JA → ID', label: 'Indonesia (ID)', sublabel: 'Jepang → Indonesia' },
  { value: 'JA → EN', label: 'English (EN)', sublabel: 'Jepang → Inggris' },
];

const UI_LANGUAGE_OPTIONS: ReadonlyArray<{ value: 'id' | 'en' | 'ja'; label: string }> = [
  { value: 'id', label: 'Indonesia' },
  { value: 'en', label: 'English' },
  { value: 'ja', label: '日本語' },
];

const JUMP_BAR_ITEMS: ReadonlyArray<{ id: SettingsSectionId; label: string; anchorId: string }> = [
  { id: 'translation', label: 'Terjemahan', anchorId: 'section-translation' },
  { id: 'engine', label: 'Engine', anchorId: 'section-engine' },
  { id: 'fonts', label: 'Font komik', anchorId: 'section-fonts' },
  { id: 'display', label: 'Tampilan', anchorId: 'section-display' },
  { id: 'advanced', label: 'Lanjutan', anchorId: 'section-advanced' },
];

const DEFAULT_FONTS = [
  'CC Wild Words',
  'Komika Text Kaps',
  'Komika Text Tight',
  'CCMeanwhile',
  'Anime Ace',
  'Bangers',
  'Manga Temple',
  'Comic Neue',
  'Architects Daughter',
  'Noto Sans JP',
  'Segoe UI',
  'Arial',
] as const;

const DEFAULT_PRESET_FONTS: Record<1 | 2 | 3 | 4 | 5, string> = {
  1: 'CC Wild Words',
  2: 'Komika Text Kaps',
  3: 'CCMeanwhile',
  4: 'Anime Ace',
  5: 'Bangers',
};

interface ManageableModelSpec {
  id: string;
  name: string;
  category: 'Deteksi' | 'OCR' | 'Inpainting';
  specMono: string;
  sizeLabel: string;
  telemetryKey?: 'yolo' | 'majime' | 'shimeji' | 'ogkalu' | 'inpainter';
  defaultInstalled: boolean;
  requiresGpu: boolean;
}

const MANAGEABLE_MODELS: ReadonlyArray<ManageableModelSpec> = [
  {
    id: 'majime_v2',
    name: 'MajimeV2 (All-in-One · 3 Kelas)',
    category: 'Deteksi',
    specMono: '95 MB · YOLO26l 1024px (Post-Detection Verification · YuchiVers Labs)',
    sizeLabel: '95 MB',
    telemetryKey: 'majime',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'shimeji_v1',
    name: 'ShimejiV1 (Speech Bubble Only)',
    category: 'Deteksi',
    specMono: '78 MB · YOLO26m 1024px (High-Precision Bubble · YuchiVers Labs)',
    sizeLabel: '78 MB',
    telemetryKey: 'shimeji',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'ogkalu',
    name: 'Ogkalu ONNX v4 (Ringan)',
    category: 'Deteksi',
    specMono: '11 MB · RT-DETR INT8 · Apache 2.0 (Rust ONNX)',
    sizeLabel: '11 MB',
    telemetryKey: 'ogkalu',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'ppocr_v4_en',
    name: 'PP-OCRv4 English',
    category: 'OCR',
    specMono: '12 MB · DBNet + SVTR (Rust ONNX)',
    sizeLabel: '12 MB',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'windows_ocr',
    name: 'Windows OCR (JA / EN / Multi)',
    category: 'OCR',
    specMono: 'Built-in · Windows WinRT API',
    sizeLabel: '0 MB',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'lama',
    name: 'Auto LaMa (ONNX)',
    category: 'Inpainting',
    specMono: '111 MB · Auto White-Halo + LaMa (Rust ONNX)',
    sizeLabel: '111 MB',
    telemetryKey: 'inpainter',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'opencv',
    name: 'Solid / Telea Inpaint',
    category: 'Inpainting',
    specMono: '0 MB · Native Rust CPU',
    sizeLabel: '0 MB',
    defaultInstalled: true,
    requiresGpu: false,
  },
];

const FONT_PREVIEW_JP = 'みんなの驚きで土砂降りになった';
const FONT_PREVIEW_ID = 'Saking kagetnya semua, turun hujan deras.';

const DETECTION_ENGINES = [
  {
    id: 'majime_v2' as const,
    label: 'MajimeV2 (All-in-One · Default)',
    status: 'Terpasang' as const,
    meta: 'Bubble + Teks + Post-Detection Verification · 1024px · 95 MB · YuchiVers Labs',
    sizeLabel: '95 MB',
  },
  {
    id: 'shimeji_v1' as const,
    label: 'ShimejiV1 (Bubble Mode)',
    status: 'Terpasang' as const,
    meta: 'High-Precision Speech Bubble · YOLO26m 1024px · 78 MB · YuchiVers Labs',
    sizeLabel: '78 MB',
  },
  {
    id: 'ogkalu' as const,
    label: 'Ogkalu (Text Mode · Ringan)',
    status: 'Terpasang' as const,
    meta: 'Apache 2.0 · Ketat ikuti teks & SFX · 11 MB · Rust ONNX',
    sizeLabel: '11 MB',
  },
];

const INPAINTING_ENGINES = [
  {
    id: 'lama' as const,
    label: 'Auto LaMa (ONNX)',
    status: 'Terpasang' as const,
    meta: 'Auto White-Halo · 111 MB · Rust ONNX',
    sizeLabel: '111 MB',
  },
  {
    id: 'opencv' as const,
    label: 'Solid / Telea Inpaint',
    status: 'Terpasang' as const,
    meta: 'Instan · CPU · 0 MB',
    sizeLabel: '0 MB',
  },
];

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
  return message.length > 36 ? `${message.slice(0, 33)}…` : message;
}

function getModelMetrics(modelId: string, provider: SupportedProvider): {
  speed: 1 | 2 | 3;
  cost: 1 | 2 | 3;
  recommended: boolean;
} {
  const lower = modelId.toLowerCase();
  if (lower.includes('flash-lite') || lower.includes('nano')) {
    const recommended =
      (provider === 'gemini' && (lower === 'gemini-2.5-flash-lite' || lower === 'gemini-3.5-flash-lite')) ||
      (provider === 'openai' && lower === 'gpt-4.1-nano');
    return { speed: 3, cost: 1, recommended };
  }
  if (lower.includes('flash') || lower.includes('mini') || lower === 'deepseek-chat') {
    const recommended =
      (provider === 'openai' && lower === 'gpt-4o-mini') ||
      (provider === 'deepseek' && lower === 'deepseek-chat');
    return { speed: 3, cost: 2, recommended };
  }
  if (lower.includes('pro') || lower.includes('reasoner') || lower === 'gpt-4o' || lower === 'gpt-4.1') {
    return { speed: 2, cost: 3, recommended: false };
  }
  return { speed: 2, cost: 2, recommended: false };
}

function DotMeter({ label, score }: { label: string; score: 1 | 2 | 3 }) {
  return (
    <span className="hf-set-dot-meter" aria-label={`${label} ${score} dari 3`}>
      <span className="hf-set-dot-meter-label">{label}</span>
      <span className="hf-set-dot-meter-dots" aria-hidden="true">
        {[1, 2, 3].map(idx => (
          <span key={idx} className={`hf-set-meter-dot ${idx <= score ? 'is-filled' : ''}`} />
        ))}
      </span>
    </span>
  );
}

function SettingsPopover({
  anchorEl,
  align = 'left',
  minWidth,
  role,
  ariaLabel,
  children,
}: {
  anchorEl: HTMLElement | null;
  align?: 'left' | 'right';
  minWidth?: number;
  role: 'listbox' | 'menu';
  ariaLabel: string;
  children: ReactNode;
}) {
  const [coords, setCoords] = useState<{
    left: number;
    width: number;
    top?: number;
    bottom?: number;
    maxHeight: number;
  } | null>(null);

  useEffect(() => {
    const update = () => {
      if (!anchorEl || typeof anchorEl.getBoundingClientRect !== 'function') return;
      const rect = anchorEl.getBoundingClientRect();
      const vw = window.innerWidth || 1024;
      const vh = window.innerHeight || 768;
      const width = Math.min(Math.max(rect.width, minWidth ?? 0), vw - 24);
      const rawLeft = align === 'right' ? rect.right - width : rect.left;
      const left = Math.max(12, Math.min(rawLeft, vw - width - 12));
      const spaceBelow = vh - rect.bottom - 12;
      const spaceAbove = rect.top - 12;
      const openUp = spaceBelow < 200 && spaceAbove > spaceBelow;
      const maxHeight = Math.max(120, Math.min(272, openUp ? spaceAbove : spaceBelow));
      setCoords(
        openUp
          ? { left, width, bottom: vh - rect.top + 6, maxHeight }
          : { left, width, top: rect.bottom + 6, maxHeight },
      );
    };
    update();
    window.addEventListener('resize', update);
    window.addEventListener('scroll', update, true);
    return () => {
      window.removeEventListener('resize', update);
      window.removeEventListener('scroll', update, true);
    };
  }, [anchorEl, align, minWidth]);

  const style: CSSProperties = coords
    ? {
        left: coords.left,
        width: coords.width,
        maxHeight: coords.maxHeight,
        ...(coords.top !== undefined ? { top: coords.top } : { bottom: coords.bottom }),
      }
    : {
        visibility: 'hidden',
        left: 0,
        top: 0,
      };

  return createPortal(
    <div
      className="hf-set-popover"
      role={role}
      aria-label={ariaLabel}
      data-atelier-select-open="true"
      data-settings-popover-menu="true"
      style={style}
    >
      {children}
    </div>,
    window.document.body,
  );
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
  };
  const defaultTypography = defaults.typography ?? {
    defaultFont: 'CC Wild Words',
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
  if (base.appearance.theme !== current.appearance.theme) count++;
  if (base.appearance.defaultExportFormat !== current.appearance.defaultExportFormat) count++;
  if (base.appearance.exportFolder !== current.appearance.exportFolder) count++;
  if (base.appearance.uiLanguage !== current.appearance.uiLanguage) count++;
  if (base.typography.defaultFont !== current.typography.defaultFont) count++;
  if (base.typography.defaultPresetSlot !== current.typography.defaultPresetSlot) count++;
  if (JSON.stringify(base.typography.presetFonts ?? {}) !== JSON.stringify(current.typography.presetFonts ?? {})) count++;
  if (JSON.stringify(base.typography.customFonts ?? []) !== JSON.stringify(current.typography.customFonts ?? [])) count++;
  if (base.typography.autoFitDefault !== current.typography.autoFitDefault) count++;
  count += downloadedModelCount;
  return count;
}

function prefersReducedMotion(): boolean {
  try {
    return Boolean(typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)')?.matches);
  } catch {
    return false;
  }
}

function scrollBodyTo(container: HTMLElement, targetTop: number, durationMs = 200): () => void {
  const maxScroll = Math.max(0, container.scrollHeight - container.clientHeight);
  const destination = Math.max(0, Math.min(targetTop, maxScroll));
  if (durationMs <= 0 || prefersReducedMotion() || typeof requestAnimationFrame !== 'function') {
    container.scrollTop = destination;
    return () => {};
  }
  const startTop = container.scrollTop;
  const delta = destination - startTop;
  if (Math.abs(delta) < 1) {
    container.scrollTop = destination;
    return () => {};
  }
  let rafId = 0;
  let cancelled = false;
  const startTime = typeof performance !== 'undefined' ? performance.now() : Date.now();
  const step = (now: number) => {
    if (cancelled) return;
    const elapsed = now - startTime;
    const t = Math.min(1, Math.max(0, elapsed / durationMs));
    const eased = 1 - Math.pow(1 - t, 3);
    container.scrollTop = startTop + delta * eased;
    if (t < 1) {
      rafId = requestAnimationFrame(step);
    } else {
      container.scrollTop = destination;
    }
  };
  rafId = requestAnimationFrame(step);
  return () => {
    cancelled = true;
    if (rafId && typeof cancelAnimationFrame === 'function') cancelAnimationFrame(rafId);
  };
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
  const [copiedKey, setCopiedKey] = useState(false);
  const [configInfo, setConfigInfo] = useState<TranslationSettings | null>(null);
  const [discoveredModels, setDiscoveredModels] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const [verifiedForKey, setVerifiedForKey] = useState<string | null>(null);

  const [apiKeyStatus, setApiKeyStatus] = useState<ApiKeyStatus>({ state: 'empty' });
  const [activeSection, setActiveSection] = useState<SettingsSectionId>(resolvedInitialSection);
  const [flashedSection, setFlashedSection] = useState<SettingsSectionId | null>(null);
  const [modelsOpen, setModelsOpen] = useState(() => resolvedInitialSection === 'engine');
  const [advancedOpen, setAdvancedOpen] = useState(() => resolvedInitialSection === 'advanced');
  const [activeSubDialog, setActiveSubDialog] = useState<null | 'prompt' | 'shortcuts'>(null);
  const [appVersion, setAppVersion] = useState<string>(FALLBACK_APP_VERSION);
  const [changelogOpen, setChangelogOpen] = useState(false);
  const [cacheInfo, setCacheInfo] = useState<SystemCacheInfo | null>(null);
  const [cacheBusy, setCacheBusy] = useState(false);
  const [cacheNotice, setCacheNotice] = useState('');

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

  useEffect(() => {
    if (!advancedOpen || !props.api) return;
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
  }, [advancedOpen, props.api]);

  const handleClearCache = async () => {
    if (!props.api || cacheBusy) return;
    setCacheBusy(true);
    setCacheNotice('');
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
      setCacheNotice(
        res.freedBytes > 0
          ? `Dibebaskan ${formatCacheBytes(res.freedBytes)} (${res.removedEntries} item)`
          : 'Cache sudah bersih'
      );
    } catch {
      setCacheNotice('Gagal membersihkan cache');
    } finally {
      setCacheBusy(false);
    }
  };

  const [downloadingModelId, setDownloadingModelId] = useState<string | null>(null);
  const [downloadProgress, setDownloadProgress] = useState<number>(0);
  const [extraInstalledModels, setExtraInstalledModels] = useState<string[]>([]);
  const [catalogFonts, setCatalogFonts] = useState<string[]>([]);

  const [openPopover, setOpenPopover] = useState<OpenPopover>(null);
  const [popoverAnchorEl, setPopoverAnchorEl] = useState<HTMLElement | null>(null);
  const [langSearch, setLangSearch] = useState('');

  const [sampleInput, setSampleInput] = useState(DEFAULT_SAMPLE_LINE);
  const [sampleOutput, setSampleOutput] = useState<string | null>(null);
  const [sampleLoading, setSampleLoading] = useState(false);
  const [sampleError, setSampleError] = useState<string | null>(null);

  const [telemetry, setTelemetry] = useState<SystemTelemetry | null>(null);

  const keyInputRef = useRef<HTMLInputElement>(null);
  const fontFileInputRef = useRef<HTMLInputElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const jumpBarRef = useRef<HTMLElement>(null);
  const verifySeqRef = useRef(0);
  const userEditedTranslateRef = useRef(false);
  const programmaticScrollUntilRef = useRef(0);
  const cancelScrollRef = useRef<(() => void) | null>(null);
  const flashTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const downloadTimerRef = useRef<ReturnType<typeof setInterval> | null>(null);

  const triggerSectionFlash = (sectionId: SettingsSectionId) => {
    if (flashTimerRef.current) clearTimeout(flashTimerRef.current);
    setFlashedSection(null);
    const apply = () => {
      setFlashedSection(sectionId);
      flashTimerRef.current = setTimeout(() => {
        setFlashedSection(prev => (prev === sectionId ? null : prev));
      }, 1200);
    };
    if (typeof requestAnimationFrame === 'function') {
      requestAnimationFrame(apply);
    } else {
      apply();
    }
  };

  const scrollToSection = (
    sectionId: SettingsSectionId,
    options: { focusFirstControl?: boolean; highlight?: boolean; instant?: boolean } = {},
  ) => {
    const body = bodyRef.current;
    const anchor = JUMP_BAR_ITEMS.find(item => item.id === sectionId)?.anchorId;
    const targetEl = anchor ? dialogRef.current?.querySelector<HTMLElement>(`#${anchor}`) : null;
    setActiveSection(sectionId);
    if (body && targetEl) {
      cancelScrollRef.current?.();
      const targetTop =
        sectionId === 'translation'
          ? 0
          : Math.max(0, targetEl.getBoundingClientRect().top - body.getBoundingClientRect().top + body.scrollTop - 12);
      const duration = options.instant ? 0 : 200;
      programmaticScrollUntilRef.current = Date.now() + (duration > 0 ? 280 : 80);
      cancelScrollRef.current = scrollBodyTo(body, targetTop, duration);
    }
    if (options.highlight) {
      triggerSectionFlash(sectionId);
    }
    if (options.focusFirstControl) {
      const firstControl = dialogRef.current?.querySelector<HTMLElement>(
        `[data-section-first-control="${sectionId}"]:not(:disabled)`,
      );
      if (firstControl) {
        firstControl.focus({ preventScroll: true });
      }
    }
  };

  const scrollToSectionRef = useRef(scrollToSection);
  scrollToSectionRef.current = scrollToSection;

  // Deep-link on open when initialSection !== 'translation'
  useEffect(() => {
    if (resolvedInitialSection === 'translation') {
      if (bodyRef.current) bodyRef.current.scrollTop = 0;
      setActiveSection('translation');
      return;
    }
    if (resolvedInitialSection === 'engine') setModelsOpen(true);
    if (resolvedInitialSection === 'advanced') setAdvancedOpen(true);
    const raf =
      typeof requestAnimationFrame === 'function'
        ? requestAnimationFrame(() => {
            scrollToSectionRef.current(resolvedInitialSection, {
              focusFirstControl: true,
              highlight: true,
            });
          })
        : null;
    return () => {
      if (raf !== null && typeof cancelAnimationFrame === 'function') cancelAnimationFrame(raf);
      cancelScrollRef.current?.();
      if (flashTimerRef.current) clearTimeout(flashTimerRef.current);
    };
  }, [resolvedInitialSection]);

  // Cleanup download interval on unmount
  useEffect(() => {
    return () => {
      if (downloadTimerRef.current) clearInterval(downloadTimerRef.current);
    };
  }, []);

  // Scroll-spy via IntersectionObserver on all 5 sections
  useEffect(() => {
    const body = bodyRef.current;
    if (!body) return;
    const sectionEls = JUMP_BAR_ITEMS.map(item => ({
      id: item.id,
      el: dialogRef.current?.querySelector<HTMLElement>(`#${item.anchorId}`) ?? null,
    })).filter((entry): entry is { id: SettingsSectionId; el: HTMLElement } => Boolean(entry.el));
    if (!sectionEls.length) return;

    const visibleMap = new Map<SettingsSectionId, number>();

    const updateFromVisibility = () => {
      if (Date.now() < programmaticScrollUntilRef.current) return;
      if (body.scrollTop <= 4) {
        setActiveSection('translation');
        return;
      }
      const nearBottom = body.scrollTop + body.clientHeight >= body.scrollHeight - 6;
      if (nearBottom) {
        setActiveSection('advanced');
        return;
      }
      const bodyTop = body.getBoundingClientRect().top;
      let bestId: SettingsSectionId | null = null;
      let bestDistance = Number.POSITIVE_INFINITY;
      for (const { id, el } of sectionEls) {
        const ratio = visibleMap.get(id) ?? 0;
        if (ratio <= 0) continue;
        const distance = Math.abs(el.getBoundingClientRect().top - bodyTop - 12);
        if (distance < bestDistance) {
          bestDistance = distance;
          bestId = id;
        }
      }
      if (bestId) setActiveSection(bestId);
    };

    let observer: IntersectionObserver | null = null;
    if (typeof IntersectionObserver !== 'undefined') {
      observer = new IntersectionObserver(
        entries => {
          for (const entry of entries) {
            const matched = sectionEls.find(item => item.el === entry.target);
            if (matched) {
              visibleMap.set(matched.id, entry.isIntersecting ? entry.intersectionRatio : 0);
            }
          }
          updateFromVisibility();
        },
        {
          root: body,
          rootMargin: '-4px 0px -60% 0px',
          threshold: [0, 0.1, 0.25, 0.5, 0.75, 1],
        },
      );
      for (const { el } of sectionEls) observer.observe(el);
    }

    const onScroll = () => updateFromVisibility();
    body.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      observer?.disconnect();
      body.removeEventListener('scroll', onScroll);
    };
  }, []);

  // Keep active jump-bar chip visible when jump bar overflows horizontally
  useEffect(() => {
    const chip = jumpBarRef.current?.querySelector<HTMLElement>(`[data-jump-section="${activeSection}"]`);
    if (chip && typeof chip.scrollIntoView === 'function') {
      chip.scrollIntoView({ inline: 'nearest', block: 'nearest' });
    }
  }, [activeSection]);

  // Hydrate installed comic font catalog from backend when available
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

  // Hydrate backend translation capabilities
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

  // Hydrate system hardware telemetry for Engine GPU chip & DirectML preference
  const [enginePrefs, setEnginePrefs] = useState<{
    executionProvider: 'auto' | 'cpu';
    directmlAvailable: boolean;
    activeProvider: string;
  }>({ executionProvider: 'auto', directmlAvailable: true, activeProvider: 'Auto (DirectML siap)' });
  const [enginePrefsBusy, setEnginePrefsBusy] = useState(false);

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

  const handleSetExecutionProvider = async (next: 'auto' | 'cpu') => {
    if (!props.api || enginePrefsBusy || enginePrefs.executionProvider === next) return;
    setEnginePrefsBusy(true);
    try {
      const updated = await props.api.setEnginePrefs(next);
      setEnginePrefs(updated);
    } catch {
      // ignore
    } finally {
      setEnginePrefsBusy(false);
    }
  };

  // Close open popovers on outside click or Escape
  useEffect(() => {
    if (!openPopover) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as HTMLElement | null;
      if (target?.closest('[data-settings-popover-root="true"], [data-settings-popover-menu="true"]')) return;
      setOpenPopover(null);
      setPopoverAnchorEl(null);
      setLangSearch('');
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        setOpenPopover(null);
        setPopoverAnchorEl(null);
        setLangSearch('');
      }
    };
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [openPopover]);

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
    const pushUnique = (name: string | undefined) => {
      const clean = (name || '').trim();
      if (!clean) return;
      if (!merged.some(item => item.toLowerCase() === clean.toLowerCase())) {
        merged.push(clean);
      }
    };
    pushUnique(draft.typography.defaultFont);
    for (const f of draft.typography.customFonts ?? []) pushUnique(f);
    for (const f of catalogFonts) pushUnique(f);
    for (const f of DEFAULT_FONTS) pushUnique(f);
    return merged;
  }, [draft.typography.defaultFont, draft.typography.customFonts, catalogFonts]);

  const presetFontsMap = useMemo<Record<1 | 2 | 3 | 4 | 5, string>>(
    () => ({
      ...DEFAULT_PRESET_FONTS,
      ...(draft.typography.presetFonts ?? {}),
    }),
    [draft.typography.presetFonts],
  );
  const selectedPresetFont = presetFontsMap[draft.typography.defaultPresetSlot] ?? draft.typography.defaultFont;

  const dirtyCount = useMemo(
    () => countSettingsDiff(baseline, draft, hasUnsavedKeyInput, extraInstalledModels.length),
    [baseline, draft, hasUnsavedKeyInput, extraInstalledModels.length],
  );

  const selectedModelMetrics = getModelMetrics(cleanSelectedModel, activeProvider);
  const activeLangOption =
    TARGET_LANGUAGE_OPTIONS.find(opt => opt.value === draft.translate.langPair) ?? TARGET_LANGUAGE_OPTIONS[0];
  const filteredLanguages = useMemo(() => {
    const q = langSearch.trim().toLowerCase();
    if (!q) return TARGET_LANGUAGE_OPTIONS;
    return TARGET_LANGUAGE_OPTIONS.filter(
      opt => opt.label.toLowerCase().includes(q) || opt.sublabel.toLowerCase().includes(q),
    );
  }, [langSearch]);

  const activeDetection =
    DETECTION_ENGINES.find(item => item.id === draft.bubbleOcr.detectionModel) ?? DETECTION_ENGINES[0];
  const activeInpainting =
    INPAINTING_ENGINES.find(item => item.id === draft.inpainting.defaultEngine) ?? INPAINTING_ENGINES[0];
  const activeUiLang =
    UI_LANGUAGE_OPTIONS.find(opt => opt.value === draft.appearance.uiLanguage) ?? UI_LANGUAGE_OPTIONS[0];

  const gpuDetected = Boolean(
    telemetry?.gpu &&
      telemetry.gpu.mode &&
      !/cpu/i.test(telemetry.gpu.mode) &&
      (telemetry.gpu.vramTotalGb > 0 || /cuda|directml|gpu|rocm|metal/i.test(telemetry.gpu.mode)),
  );
  const gpuTooltip = gpuDetected && telemetry?.gpu
    ? `${telemetry.gpu.shortName || telemetry.gpu.name}${telemetry.gpu.vramTotalGb > 0 ? ` · ${telemetry.gpu.vramTotalGb.toFixed(1)} GB VRAM` : ''}`
    : 'Akselerasi CPU lokal aktif';

  const displayedSampleOutput =
    sampleOutput ?? samplePreviewForPreset(activePresetId, draft.translate.langPair);

  const isModelInstalled = (spec: ManageableModelSpec): boolean => {
    if (extraInstalledModels.includes(spec.id)) return true;
    if (spec.telemetryKey && telemetry?.engines) {
      return telemetry.engines[spec.telemetryKey] === 'ready';
    }
    return spec.defaultInstalled;
  };

  const installedModelCount = MANAGEABLE_MODELS.filter(isModelInstalled).length;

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
    setApiKeyInput('');
    setSampleOutput(null);
    setSampleError(null);
    const nextMatchesSaved =
      Boolean(configInfo?.configured) && normalizeProvider(configInfo?.providerName) === nextProvider;
    setApiKeyStatus(
      nextMatchesSaved
        ? { state: 'connected', latencyMs: configInfo?.latencyMs ?? 0 }
        : { state: 'empty' },
    );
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
    const trimmed = raw.trim();
    if (!trimmed) {
      setApiKeyStatus({ state: 'empty' });
    } else {
      setApiKeyStatus({ state: 'untested' });
    }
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
    setOpenPopover(null);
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
      setDiscoveredModels([]);
      setVerifiedForKey(null);
      setApiKeyStatus({ state: 'empty' });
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
    setCopiedKey(true);
    setTimeout(() => setCopiedKey(false), 1200);
    setOpenPopover(null);
  };

  const handleReplaceKey = () => {
    setOpenPopover(null);
    setEditingKey(true);
    setApiKeyInput('');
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
        window.document.documentElement.dataset.theme = nextSettings.appearance.theme;
      }

      saveAtelierSettings(nextSettings);
      setBaseline(nextSettings);
      setDraft(nextSettings);
      setApiKeyInput('');
      setEditingKey(false);
      setKeyDirty(false);
      setExtraInstalledModels([]);
      props.onAtelierSettingsApplied?.(nextSettings);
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

  // Global Ctrl+Enter saves main Settings dialog when dirty & no sub-dialog is open
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (activeSubDialogRef.current) return;
      if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') {
        event.preventDefault();
        event.stopPropagation();
        void handleSaveRef.current();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, []);

  const handleClose = () => {
    if (!saving) props.onClose();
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

  const togglePopover = (name: Exclude<OpenPopover, null>, anchor: HTMLElement | null) => {
    setLangSearch('');
    setOpenPopover(prev => {
      if (prev === name) {
        setPopoverAnchorEl(null);
        return null;
      }
      setPopoverAnchorEl(anchor);
      return name;
    });
  };

  const activePromptDisplay = isCustomPrompt ? 'Kustom' : selectedPreset.name;

  return (
    <ModalFrame
      title="Pengaturan"
      ariaLabelledBy="hf-set-dialog-title"
      skipAutoFocus={resolvedInitialSection !== 'translation'}
      onClose={handleClose}
      className="atelier-settings-modal"
    >
      <div className="hf-settings-dialog" ref={dialogRef} data-settings-dialog="v2">
        {/* STICKY HEADER (48px) */}
        <div className="hf-set-header">
          <div className="hf-set-header-brand">
            <MangaCleanLogo size={22} />
            <h2 id="hf-set-dialog-title" className="hf-set-header-title">
              Pengaturan
            </h2>
          </div>
          <button
            type="button"
            className="hf-set-icon-btn"
            aria-label="Tutup Pengaturan"
            onClick={handleClose}
          >
            <X size={16} strokeWidth={1.5} />
          </button>
        </div>

        {/* STICKY JUMP BAR (36px section anchor nav — NOT role="tablist") */}
        <nav className="hf-set-jumpbar" ref={jumpBarRef} aria-label="Navigasi bagian pengaturan">
          {JUMP_BAR_ITEMS.map(item => {
            const active = activeSection === item.id;
            return (
              <a
                key={item.id}
                href={`#${item.anchorId}`}
                data-jump-section={item.id}
                className={`hf-set-jump-chip ${active ? 'is-active' : ''}`}
                aria-current={active ? 'location' : undefined}
                onClick={event => {
                  event.preventDefault();
                  scrollToSection(item.id, { highlight: true });
                }}
              >
                {item.label}
              </a>
            );
          })}
        </nav>

        {/* SCROLL BODY (560×640 single-column, sticky header + jump bar + footer) */}
        <div className="hf-set-body" ref={bodyRef}>
          {/* SECTION 1 — TERJEMAHAN (100% visible without scroll when opened from top) */}
          <section id="section-translation" className="hf-set-section" aria-labelledby="set-sec-translation">
            <h3
              id="set-sec-translation"
              className={`hf-set-section-title ${flashedSection === 'translation' ? 'is-highlighted' : ''}`}
            >
              Terjemahan
            </h3>

            {/* Row 1: Penyedia + Bahasa target */}
            <div className="hf-set-row-split">
              <div className="hf-set-field hf-set-provider-col">
                <span className="hf-set-label">Penyedia</span>
                <div className="hf-set-segmented" role="group" aria-label="Penyedia terjemahan">
                  {PROVIDER_SEGMENTS.map((seg, idx) => {
                    const active = activeProvider === seg.value;
                    return (
                      <button
                        key={seg.value}
                        type="button"
                        data-section-first-control={idx === 0 ? 'translation' : undefined}
                        className={`hf-set-seg-btn ${active ? 'is-active' : ''}`}
                        aria-pressed={active}
                        onClick={() => handleProviderChange(seg.value)}
                      >
                        {seg.label}
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="hf-set-field hf-set-lang-col" data-settings-popover-root="true">
                <span className="hf-set-label">Bahasa target</span>
                <div className="hf-set-dropdown-wrap">
                  <button
                    type="button"
                    className="hf-set-select-trigger"
                    aria-haspopup="listbox"
                    aria-expanded={openPopover === 'language'}
                    onClick={event => togglePopover('language', event.currentTarget)}
                  >
                    <span className="hf-set-select-value">{activeLangOption.label}</span>
                    <ChevronDown size={14} strokeWidth={1.5} className="hf-set-chevron" />
                  </button>
                  {openPopover === 'language' && (
                    <SettingsPopover
                      anchorEl={popoverAnchorEl}
                      minWidth={196}
                      role="listbox"
                      ariaLabel="Pilih bahasa target"
                    >
                      <div className="hf-set-popover-search">
                        <Search size={13} strokeWidth={1.5} className="hf-set-muted-icon" />
                        <input
                          type="text"
                          value={langSearch}
                          onChange={event => setLangSearch(event.target.value)}
                          placeholder="Cari bahasa..."
                          aria-label="Cari bahasa target"
                          autoFocus
                        />
                      </div>
                      {filteredLanguages.map(opt => {
                        const selected = opt.value === draft.translate.langPair;
                        return (
                          <button
                            key={opt.value}
                            type="button"
                            role="option"
                            aria-selected={selected}
                            className={`hf-set-popover-item ${selected ? 'is-selected' : ''}`}
                            onClick={() => {
                              userEditedTranslateRef.current = true;
                              setSampleOutput(null);
                              setDraft(prev => ({
                                ...prev,
                                translate: { ...prev.translate, langPair: opt.value },
                              }));
                              setOpenPopover(null);
                              setLangSearch('');
                            }}
                          >
                            <div className="hf-set-popover-item-text">
                              <span className="hf-set-popover-item-title">{opt.label}</span>
                              <span className="hf-set-popover-item-sub">{opt.sublabel}</span>
                            </div>
                            {selected && <Check size={14} strokeWidth={1.5} className="hf-set-check" />}
                          </button>
                        );
                      })}
                    </SettingsPopover>
                  )}
                </div>
              </div>
            </div>

            {/* Row 2: API Key (single status chip + mono field + ... menu + Test) */}
            <div className="hf-set-field">
              <div className="hf-set-label-row">
                <label htmlFor="yuchi-api-key-input" className="hf-set-label">
                  API Key
                </label>
                {effectiveApiKeyStatus.state === 'connected' && (
                  <span className="hf-set-status-chip is-ok" role="status">
                    <span className="hf-set-status-dot" aria-hidden="true" />
                    {effectiveApiKeyStatus.latencyMs > 0
                      ? `Terhubung · ${effectiveApiKeyStatus.latencyMs} ms`
                      : 'Terhubung'}
                  </span>
                )}
                {effectiveApiKeyStatus.state === 'untested' && (
                  <span className="hf-set-status-chip is-untested" role="status">
                    Belum diuji
                  </span>
                )}
                {effectiveApiKeyStatus.state === 'testing' && (
                  <span className="hf-set-status-chip is-testing" role="status">
                    <Loader2 size={12} strokeWidth={1.5} className="hf-set-spin" aria-hidden="true" />
                    Menguji...
                  </span>
                )}
                {effectiveApiKeyStatus.state === 'empty' && (
                  <span className="hf-set-status-chip is-empty" role="status">
                    Belum diisi
                  </span>
                )}
                {effectiveApiKeyStatus.state === 'error' && (
                  <span className="hf-set-status-chip is-error" role="status">
                    <AlertTriangle size={12} strokeWidth={1.5} aria-hidden="true" />
                    {effectiveApiKeyStatus.reason}
                  </span>
                )}
              </div>

              <div className="hf-set-key-row">
                <div
                  className={`hf-set-key-field ${effectiveApiKeyStatus.state === 'error' ? 'is-error' : ''}`}
                  data-settings-popover-root="true"
                >
                  <input
                    id="yuchi-api-key-input"
                    ref={keyInputRef}
                    data-autofocus={
                      resolvedInitialSection === 'translation' && (props.needsGeminiKey || !hasKeyAvailable)
                        ? 'true'
                        : undefined
                    }
                    type={showingSavedMask || showKey ? 'text' : 'password'}
                    className="hf-set-key-input"
                    value={showingSavedMask ? (configInfo?.keyPreview || '') : apiKeyInput}
                    readOnly={showingSavedMask}
                    autoComplete="off"
                    spellCheck={false}
                    placeholder={
                      activeProvider === 'gemini'
                        ? 'AIzaSy••••••••••••••••'
                        : 'sk-••••••••••••••••'
                    }
                    onFocus={() => {
                      if (showingSavedMask) {
                        setEditingKey(true);
                        setApiKeyInput('');
                      }
                    }}
                    onBlur={() => {
                      if (!apiKeyInput && !keyDirty && savedProviderMatches) {
                        setEditingKey(false);
                      }
                    }}
                    onChange={event => handleKeyChange(event.target.value)}
                  />
                  <button
                    type="button"
                    className="hf-set-key-more-btn"
                    aria-label="Aksi API key"
                    aria-haspopup="menu"
                    aria-expanded={openPopover === 'keyMenu'}
                    onClick={event => togglePopover('keyMenu', event.currentTarget)}
                  >
                    <MoreHorizontal size={16} strokeWidth={1.5} />
                  </button>

                  {openPopover === 'keyMenu' && (
                    <SettingsPopover
                      anchorEl={popoverAnchorEl}
                      align="right"
                      minWidth={172}
                      role="menu"
                      ariaLabel="Menu aksi API key"
                    >
                      <button
                        type="button"
                        role="menuitem"
                        className="hf-set-popover-action"
                        onClick={() => {
                          setShowKey(prev => !prev);
                          setOpenPopover(null);
                        }}
                      >
                        {showKey ? <EyeOff size={14} strokeWidth={1.5} /> : <Eye size={14} strokeWidth={1.5} />}
                        <span>{showKey ? 'Sembunyikan key' : 'Tampilkan key'}</span>
                      </button>
                      <button
                        type="button"
                        role="menuitem"
                        className="hf-set-popover-action"
                        disabled={!hasKeyAvailable}
                        onClick={handleCopyKey}
                      >
                        <Copy size={14} strokeWidth={1.5} />
                        <span>{copiedKey ? 'Tersalin' : 'Salin key'}</span>
                      </button>
                      <button
                        type="button"
                        role="menuitem"
                        className="hf-set-popover-action"
                        onClick={handleReplaceKey}
                      >
                        <RefreshCw size={14} strokeWidth={1.5} />
                        <span>Ganti key</span>
                      </button>
                      <div className="hf-set-popover-divider" />
                      <button
                        type="button"
                        role="menuitem"
                        className="hf-set-popover-action is-danger"
                        disabled={!hasKeyAvailable || saving}
                        onClick={() => void handleClearKey()}
                      >
                        <Trash2 size={14} strokeWidth={1.5} />
                        <span>Hapus key</span>
                      </button>
                    </SettingsPopover>
                  )}
                </div>

                <button
                  type="button"
                  className="hf-set-btn hf-set-btn-secondary hf-set-test-btn"
                  disabled={effectiveApiKeyStatus.state === 'testing' || !hasKeyAvailable}
                  onClick={() => void runTest()}
                >
                  Test
                </button>
              </div>

              <div className="hf-set-helper-row">
                <span>Terenkripsi di perangkat ini</span>
                <a
                  href={PROVIDER_KEY_URLS[activeProvider]}
                  target="_blank"
                  rel="noreferrer"
                  className="hf-set-link"
                  onClick={event => {
                    event.preventDefault();
                    void openExternalUrl(PROVIDER_KEY_URLS[activeProvider]);
                  }}
                >
                  <span>Dapatkan key</span>
                  <ExternalLink size={12} strokeWidth={1.5} aria-hidden="true" />
                </a>
              </div>
            </div>

            {/* Row 3: Model (520×32 rich dropdown with neutral 3-dot speed & cost meters) */}
            <div className="hf-set-field" data-settings-popover-root="true">
              <span className="hf-set-label">Model</span>
              <div className="hf-set-dropdown-wrap">
                <button
                  type="button"
                  className="hf-set-select-trigger hf-set-model-trigger"
                  aria-haspopup="listbox"
                  aria-expanded={openPopover === 'model'}
                  onClick={event => togglePopover('model', event.currentTarget)}
                >
                  <span className="hf-set-model-left">
                    <span className="hf-set-model-id">{cleanSelectedModel}</span>
                    {selectedModelMetrics.recommended && (
                      <span className="hf-set-neutral-chip">Disarankan</span>
                    )}
                  </span>
                  <span className="hf-set-model-right">
                    <DotMeter label="Cepat" score={selectedModelMetrics.speed} />
                    <DotMeter label="Biaya" score={selectedModelMetrics.cost} />
                    <ChevronDown size={14} strokeWidth={1.5} className="hf-set-chevron" />
                  </span>
                </button>

                {openPopover === 'model' && (
                  <SettingsPopover
                    anchorEl={popoverAnchorEl}
                    role="listbox"
                    ariaLabel="Pilih model terjemahan"
                  >
                    {selectModelIds.map(id => {
                      const metrics = getModelMetrics(id, activeProvider);
                      const selected = id === cleanSelectedModel;
                      return (
                        <button
                          key={id}
                          type="button"
                          role="option"
                          aria-selected={selected}
                          className={`hf-set-popover-item hf-set-model-option ${selected ? 'is-selected' : ''}`}
                          onClick={() => {
                            userEditedTranslateRef.current = true;
                            setDraft(prev => ({
                              ...prev,
                              translate: {
                                ...prev.translate,
                                model: id,
                                autoPickCheapest: false,
                                modelStrategy: 'manual',
                              },
                            }));
                            setOpenPopover(null);
                            setPopoverAnchorEl(null);
                          }}
                        >
                          <span className="hf-set-model-left">
                            <span className="hf-set-model-id">{id}</span>
                            {metrics.recommended && (
                              <span className="hf-set-neutral-chip">Disarankan</span>
                            )}
                          </span>
                          <span className="hf-set-model-right">
                            <DotMeter label="Cepat" score={metrics.speed} />
                            <DotMeter label="Biaya" score={metrics.cost} />
                            {selected && <Check size={14} strokeWidth={1.5} className="hf-set-check" />}
                          </span>
                        </button>
                      );
                    })}
                  </SettingsPopover>
                )}
              </div>
            </div>

            {/* Row 4: Prompt terjemahan (Dropdown + Ghost Kustomisasi -> sub-dialog 05.1f) */}
            <div className="hf-set-field">
              <span className="hf-set-label">Prompt terjemahan</span>
              <div className="hf-set-prompt-row">
                <div className="hf-set-dropdown-wrap hf-set-flex-1" data-settings-popover-root="true">
                  <button
                    type="button"
                    className="hf-set-select-trigger"
                    aria-haspopup="listbox"
                    aria-expanded={openPopover === 'prompt'}
                    onClick={event => togglePopover('prompt', event.currentTarget)}
                  >
                    <span className="hf-set-select-value">{activePromptDisplay}</span>
                    <ChevronDown size={14} strokeWidth={1.5} className="hf-set-chevron" />
                  </button>

                  {openPopover === 'prompt' && (
                    <SettingsPopover
                      anchorEl={popoverAnchorEl}
                      role="listbox"
                      ariaLabel="Pilih preset prompt terjemahan"
                    >
                      {builtinPresets.map(preset => {
                        const selected = activePresetId === preset.id;
                        return (
                          <button
                            key={preset.id}
                            type="button"
                            role="option"
                            aria-selected={selected}
                            className={`hf-set-popover-item ${selected ? 'is-selected' : ''}`}
                            onClick={() => {
                              userEditedTranslateRef.current = true;
                              setSampleOutput(null);
                              setDraft(prev => ({
                                ...prev,
                                translate: { ...prev.translate, activePresetId: preset.id },
                              }));
                              setOpenPopover(null);
                            }}
                          >
                            <div className="hf-set-popover-item-text">
                              <span className="hf-set-popover-item-title">{preset.name}</span>
                              {preset.sublabel && (
                                <span className="hf-set-popover-item-sub">{preset.sublabel}</span>
                              )}
                            </div>
                            {selected && <Check size={14} strokeWidth={1.5} className="hf-set-check" />}
                          </button>
                        );
                      })}
                      <div className="hf-set-popover-divider" />
                      <button
                        type="button"
                        role="option"
                        aria-selected={isCustomPrompt}
                        className={`hf-set-popover-item ${isCustomPrompt ? 'is-selected' : ''}`}
                        onClick={() => {
                          userEditedTranslateRef.current = true;
                          setSampleOutput(null);
                          setDraft(prev => ({
                            ...prev,
                            translate: {
                              ...prev.translate,
                              activePresetId: 'custom',
                              customPrompt: prev.translate.customPrompt.trim() || selectedPreset.prompt,
                            },
                          }));
                          setOpenPopover(null);
                        }}
                      >
                        <div className="hf-set-popover-item-text">
                          <span className="hf-set-popover-item-title">Kustom</span>
                          <span className="hf-set-popover-item-sub">
                            Tulis instruksi gaya bahasa &amp; glosarium sendiri
                          </span>
                        </div>
                        {isCustomPrompt && <Check size={14} strokeWidth={1.5} className="hf-set-check" />}
                      </button>
                    </SettingsPopover>
                  )}
                </div>

                <button
                  type="button"
                  className="hf-set-btn hf-set-btn-ghost hf-set-customize-btn"
                  onClick={() => setActiveSubDialog('prompt')}
                >
                  <Pencil size={13} strokeWidth={1.5} />
                  <span>Kustomisasi</span>
                </button>
              </div>
            </div>

            {/* Row 5: Uji kalimat (1 compact 36px bar) */}
            <div className="hf-set-field">
              <span className="hf-set-label">Uji kalimat</span>
              <div className="hf-set-sample-bar">
                <input
                  type="text"
                  className="hf-set-sample-input"
                  aria-label="Kalimat uji terjemahan"
                  value={sampleInput}
                  onChange={event => setSampleInput(event.target.value)}
                  onKeyDown={event => {
                    if (event.key === 'Enter') {
                      event.preventDefault();
                      void handleRunSamplePreview();
                    }
                  }}
                />
                <button
                  type="button"
                  className="hf-set-sample-run"
                  aria-label="Terjemahkan kalimat uji"
                  title="Terjemahkan kalimat dengan prompt aktif"
                  disabled={sampleLoading}
                  onClick={() => void handleRunSamplePreview()}
                >
                  {sampleLoading ? (
                    <Loader2 size={14} strokeWidth={1.5} className="hf-set-spin" />
                  ) : (
                    <ArrowRight size={14} strokeWidth={1.5} />
                  )}
                </button>
                <span
                  className={`hf-set-sample-output ${sampleError ? 'is-error' : ''}`}
                  title={sampleError || displayedSampleOutput}
                >
                  {sampleError || displayedSampleOutput}
                </span>
              </div>
            </div>
          </section>

          <hr className="hf-set-divider" />

          {/* SECTION 2 — ENGINE (2 equal columns + GPU chip + Kelola model accordion) */}
          <section id="section-engine" className="hf-set-section" aria-labelledby="set-sec-engine">
            <div className="hf-set-section-header">
              <h3
                id="set-sec-engine"
                className={`hf-set-section-title ${flashedSection === 'engine' ? 'is-highlighted' : ''}`}
              >
                Engine
              </h3>
              <span
                className={`hf-set-hw-chip ${gpuDetected ? 'is-gpu' : ''}`}
                title={gpuTooltip}
              >
                {gpuDetected && <span className="hf-set-status-dot" aria-hidden="true" />}
                {gpuDetected ? 'GPU terdeteksi' : 'CPU saja'}
              </span>
            </div>

            <div className="hf-set-engine-grid">
              {/* Left: Model deteksi */}
              <div className="hf-set-field" data-settings-popover-root="true">
                <span className="hf-set-label">Model deteksi</span>
                <div className="hf-set-dropdown-wrap">
                  <button
                    type="button"
                    data-section-first-control="engine"
                    className="hf-set-select-trigger hf-set-engine-trigger"
                    aria-haspopup="listbox"
                    aria-expanded={openPopover === 'detection'}
                    onClick={event => togglePopover('detection', event.currentTarget)}
                  >
                    <span className="hf-set-select-value">{activeDetection.label}</span>
                    <span className="hf-set-engine-right">
                      <span className="hf-set-neutral-chip">{activeDetection.status}</span>
                      <ChevronDown size={14} strokeWidth={1.5} className="hf-set-chevron" />
                    </span>
                  </button>
                  {openPopover === 'detection' && (
                    <SettingsPopover
                      anchorEl={popoverAnchorEl}
                      role="listbox"
                      ariaLabel="Pilih model deteksi"
                    >
                      {DETECTION_ENGINES.map(engine => {
                        const selected = engine.id === draft.bubbleOcr.detectionModel;
                        return (
                          <button
                            key={engine.id}
                            type="button"
                            role="option"
                            aria-selected={selected}
                            className={`hf-set-popover-item ${selected ? 'is-selected' : ''}`}
                            onClick={() => {
                              setDraft(prev => ({
                                ...prev,
                                bubbleOcr: { ...prev.bubbleOcr, detectionModel: engine.id },
                              }));
                              setOpenPopover(null);
                            }}
                          >
                            <div className="hf-set-popover-item-text">
                              <span className="hf-set-popover-item-title">{engine.label}</span>
                              <span className="hf-set-popover-item-sub is-mono">{engine.meta}</span>
                            </div>
                            {selected && <Check size={14} strokeWidth={1.5} className="hf-set-check" />}
                          </button>
                        );
                      })}
                    </SettingsPopover>
                  )}
                </div>

                {downloadingModelId === activeDetection.id ? (
                  <div className="hf-set-dl-wrap">
                    <div className="hf-set-dl-track">
                      <div className="hf-set-dl-fill" style={{ width: `${Math.min(100, Math.max(0, downloadProgress))}%` }} />
                    </div>
                    <span className="hf-set-engine-meta">
                      Mengunduh {downloadProgress}% · {activeDetection.sizeLabel}
                    </span>
                  </div>
                ) : (
                  <span className="hf-set-engine-meta">{activeDetection.meta}</span>
                )}
              </div>

              {/* Right: Mode inpainting */}
              <div className="hf-set-field" data-settings-popover-root="true">
                <span className="hf-set-label">Mode inpainting</span>
                <div className="hf-set-dropdown-wrap">
                  <button
                    type="button"
                    className="hf-set-select-trigger hf-set-engine-trigger"
                    aria-haspopup="listbox"
                    aria-expanded={openPopover === 'inpainting'}
                    onClick={event => togglePopover('inpainting', event.currentTarget)}
                  >
                    <span className="hf-set-select-value">{activeInpainting.label}</span>
                    <span className="hf-set-engine-right">
                      <span className="hf-set-neutral-chip">{activeInpainting.status}</span>
                      <ChevronDown size={14} strokeWidth={1.5} className="hf-set-chevron" />
                    </span>
                  </button>
                  {openPopover === 'inpainting' && (
                    <SettingsPopover
                      anchorEl={popoverAnchorEl}
                      role="listbox"
                      ariaLabel="Pilih mode inpainting"
                    >
                      {INPAINTING_ENGINES.map(engine => {
                        const selected = engine.id === draft.inpainting.defaultEngine;
                        return (
                          <button
                            key={engine.id}
                            type="button"
                            role="option"
                            aria-selected={selected}
                            className={`hf-set-popover-item ${selected ? 'is-selected' : ''}`}
                            onClick={() => {
                              setDraft(prev => ({
                                ...prev,
                                inpainting: { ...prev.inpainting, defaultEngine: engine.id },
                              }));
                              setOpenPopover(null);
                            }}
                          >
                            <div className="hf-set-popover-item-text">
                              <span className="hf-set-popover-item-title">{engine.label}</span>
                              <span className="hf-set-popover-item-sub is-mono">{engine.meta}</span>
                            </div>
                            {selected && <Check size={14} strokeWidth={1.5} className="hf-set-check" />}
                          </button>
                        );
                      })}
                    </SettingsPopover>
                  )}
                </div>

                {downloadingModelId === activeInpainting.id ? (
                  <div className="hf-set-dl-wrap">
                    <div className="hf-set-dl-track">
                      <div className="hf-set-dl-fill" style={{ width: `${Math.min(100, Math.max(0, downloadProgress))}%` }} />
                    </div>
                    <span className="hf-set-engine-meta">
                      Mengunduh {downloadProgress}% · {activeInpainting.sizeLabel}
                    </span>
                  </div>
                ) : (
                  <span className="hf-set-engine-meta">{activeInpainting.meta}</span>
                )}
              </div>
            </div>

            {/* DirectML GPU / CPU acceleration toggle (C10) */}
            <div className="hf-set-field" style={{ marginTop: 12 }}>
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 8, marginBottom: 6 }}>
                <span className="hf-set-label" style={{ marginBottom: 0 }}>Akselerasi ONNX (LaMa, Ogkalu, PP-OCR)</span>
                <span className="hf-set-neutral-chip" title="Execution provider ONNX Runtime yang sedang aktif">
                  {enginePrefs.activeProvider}
                </span>
              </div>
              <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                <button
                  type="button"
                  className={`hf-set-btn ${enginePrefs.executionProvider === 'auto' ? 'hf-set-btn-primary' : 'hf-set-btn-secondary'}`}
                  disabled={enginePrefsBusy || !props.api}
                  onClick={() => void handleSetExecutionProvider('auto')}
                >
                  Auto GPU (DirectML)
                </button>
                <button
                  type="button"
                  className={`hf-set-btn ${enginePrefs.executionProvider === 'cpu' ? 'hf-set-btn-primary' : 'hf-set-btn-secondary'}`}
                  disabled={enginePrefsBusy || !props.api}
                  onClick={() => void handleSetExecutionProvider('cpu')}
                >
                  CPU saja
                </button>
              </div>
              <span className="hf-set-engine-meta" style={{ marginTop: 4 }}>
                Auto GPU memakai DirectX 12 (NVIDIA / AMD / Intel) dan otomatis kembali ke CPU bila driver tidak mendukung.
              </span>
            </div>

            {/* Accordion: Kelola model (deteksi, OCR, inpainting) */}
            <div className="hf-set-models-accordion">
              <button
                type="button"
                className="hf-set-models-toggle"
                aria-expanded={modelsOpen}
                aria-controls="set-engine-models-list"
                onClick={() => setModelsOpen(prev => !prev)}
              >
                <span className="hf-set-models-toggle-left">
                  <span className="hf-set-models-toggle-title">Kelola model</span>
                  <span className="hf-set-models-count">
                    {installedModelCount}/{MANAGEABLE_MODELS.length} terpasang
                  </span>
                </span>
                <ChevronDown
                  size={14}
                  strokeWidth={1.5}
                  className={`hf-set-chevron ${modelsOpen ? 'is-open' : ''}`}
                  aria-hidden="true"
                />
              </button>

              {modelsOpen && (
                <div id="set-engine-models-list" className="hf-set-models-list" role="list" aria-label="Daftar model lokal">
                  {MANAGEABLE_MODELS.map(spec => {
                    const installed = isModelInstalled(spec);
                    const isDownloading = downloadingModelId === spec.id;
                    const needsGpu = !installed && spec.requiresGpu && !gpuDetected;
                    return (
                      <div key={spec.id} className="hf-set-model-item" role="listitem">
                        <div className="hf-set-model-row">
                          <div className="hf-set-model-info">
                            <span className="hf-set-model-name-row">
                              <span className="hf-set-model-name">{spec.name}</span>
                              <span className="hf-set-model-cat">{spec.category}</span>
                            </span>
                            <span className="hf-set-model-spec">{spec.specMono}</span>
                          </div>
                          <div className="hf-set-model-status">
                            {isDownloading ? (
                              <span className="hf-set-model-dl-pct">{downloadProgress}%</span>
                            ) : installed ? (
                              <span className="hf-set-neutral-chip is-installed">Terpasang</span>
                            ) : needsGpu ? (
                              <span className="hf-set-neutral-chip is-needs-gpu">Perlu GPU</span>
                            ) : (
                              <button
                                type="button"
                                className="hf-set-btn hf-set-btn-secondary hf-set-model-dl-btn"
                                disabled={Boolean(downloadingModelId)}
                                onClick={() => handleDownloadModel(spec)}
                              >
                                <Download size={12} strokeWidth={1.5} aria-hidden="true" />
                                <span>Unduh</span>
                              </button>
                            )}
                          </div>
                        </div>
                        {isDownloading && (
                          <div className="hf-set-dl-track hf-set-model-dl-bar" aria-label={`Mengunduh ${spec.name} ${downloadProgress}%`}>
                            <div
                              className="hf-set-dl-fill"
                              style={{ width: `${Math.min(100, Math.max(0, downloadProgress))}%` }}
                            />
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </section>

          <hr className="hf-set-divider" />

          {/* SECTION 3 — FONT KOMIK (Standalone section moved out of Lanjutan) */}
          <section id="section-fonts" className="hf-set-section" aria-labelledby="set-sec-fonts">
            <h3
              id="set-sec-fonts"
              className={`hf-set-section-title ${flashedSection === 'fonts' ? 'is-highlighted' : ''}`}
            >
              Font komik
            </h3>

            {/* Dropdown Font default (renders font name in its own font) */}
            <div className="hf-set-field" data-settings-popover-root="true">
              <label htmlFor="yuchi-default-font-trigger" className="hf-set-label">
                Font default
              </label>
              <div className="hf-set-dropdown-wrap">
                <button
                  id="yuchi-default-font-trigger"
                  type="button"
                  data-section-first-control="fonts"
                  className="hf-set-select-trigger"
                  aria-haspopup="listbox"
                  aria-expanded={openPopover === 'font'}
                  onClick={event => togglePopover('font', event.currentTarget)}
                >
                  <span
                    className="hf-set-select-value"
                    style={{ fontFamily: `"${draft.typography.defaultFont}", var(--font-ui)` }}
                  >
                    {draft.typography.defaultFont}
                  </span>
                  <ChevronDown size={14} strokeWidth={1.5} className="hf-set-chevron" />
                </button>
                {openPopover === 'font' && (
                  <SettingsPopover
                    anchorEl={popoverAnchorEl}
                    role="listbox"
                    ariaLabel="Pilih font default"
                  >
                    {availableFonts.map(font => {
                      const selected = font === draft.typography.defaultFont;
                      return (
                        <button
                          key={font}
                          type="button"
                          role="option"
                          aria-selected={selected}
                          className={`hf-set-popover-item ${selected ? 'is-selected' : ''}`}
                          onClick={() => {
                            setDraft(prev => ({
                              ...prev,
                              typography: { ...prev.typography, defaultFont: font },
                            }));
                            setOpenPopover(null);
                          }}
                        >
                          <span
                            className="hf-set-popover-item-title"
                            style={{ fontFamily: `"${font}", var(--font-ui)` }}
                          >
                            {font}
                          </span>
                          {selected && <Check size={14} strokeWidth={1.5} className="hf-set-check" />}
                        </button>
                      );
                    })}
                  </SettingsPopover>
                )}
              </div>
            </div>

            {/* 20px bilingual preview in selected font */}
            <div className="hf-set-font-preview" aria-label="Pratinjau font komik">
              <p
                className="hf-set-font-preview-line"
                style={{ fontFamily: `"${draft.typography.defaultFont}", var(--font-ui)` }}
              >
                {FONT_PREVIEW_JP}
              </p>
              <p
                className="hf-set-font-preview-line is-secondary"
                style={{ fontFamily: `"${draft.typography.defaultFont}", var(--font-ui)` }}
              >
                {FONT_PREVIEW_ID}
              </p>
            </div>

            {/* Segmented preset 1..5 + mapped font name below */}
            <div className="hf-set-field">
              <span className="hf-set-label">Preset tipografi</span>
              <div className="hf-set-preset-stack">
                <div className="hf-set-segmented hf-set-seg-presets" role="group" aria-label="Preset tipografi 1 sampai 5">
                  {([1, 2, 3, 4, 5] as const).map(slot => {
                    const active = draft.typography.defaultPresetSlot === slot;
                    return (
                      <button
                        key={slot}
                        type="button"
                        className={`hf-set-seg-btn has-underline ${active ? 'is-active' : ''}`}
                        aria-pressed={active}
                        onClick={() =>
                          setDraft(prev => ({
                            ...prev,
                            typography: { ...prev.typography, defaultPresetSlot: slot },
                          }))
                        }
                      >
                        {slot}
                      </button>
                    );
                  })}
                </div>
                <div className="hf-set-preset-caption" aria-live="polite">
                  <span className="hf-set-preset-caption-slot">Preset {draft.typography.defaultPresetSlot}: </span>
                  <span
                    className="hf-set-preset-caption-font"
                    style={{ fontFamily: `"${selectedPresetFont}", var(--font-ui)` }}
                  >
                    {selectedPresetFont}
                  </span>
                </div>
              </div>
            </div>

            {/* Tambah font (.ttf / .otf) + mono installed count */}
            <div className="hf-set-font-footer">
              <input
                ref={fontFileInputRef}
                type="file"
                accept=".ttf,.otf"
                multiple
                className="hf-set-sr-input"
                aria-label="Unggah berkas font .ttf atau .otf"
                onChange={event => void handleAddFontFiles(event.target.files)}
              />
              <button
                type="button"
                className="hf-set-btn hf-set-btn-secondary"
                onClick={() => fontFileInputRef.current?.click()}
              >
                <Upload size={14} strokeWidth={1.5} aria-hidden="true" />
                <span>Tambah font</span>
              </button>
              <span className="hf-set-font-count">{availableFonts.length} font terpasang</span>
            </div>
          </section>

          <hr className="hf-set-divider" />

          {/* SECTION 4 — TAMPILAN & EKSPOR (4 uniform 40px rows) */}
          <section id="section-display" className="hf-set-section" aria-labelledby="set-sec-display">
            <h3
              id="set-sec-display"
              className={`hf-set-section-title ${flashedSection === 'display' ? 'is-highlighted' : ''}`}
            >
              Tampilan &amp; Ekspor
            </h3>

            <div className="hf-set-list-rows">
              {/* Row 1: Tema */}
              <div className="hf-set-list-row">
                <span className="hf-set-row-label">Tema</span>
                <div className="hf-set-segmented hf-set-seg-theme" role="group" aria-label="Tema tampilan">
                  {(
                    [
                      { value: 'sumi-dark', label: 'Sumi Dark' },
                      { value: 'washi-light', label: 'Washi Light' },
                    ] as const
                  ).map((opt, idx) => {
                    const active = draft.appearance.theme === opt.value;
                    return (
                      <button
                        key={opt.value}
                        type="button"
                        data-section-first-control={idx === 0 ? 'display' : undefined}
                        className={`hf-set-seg-btn ${active ? 'is-active' : ''}`}
                        aria-pressed={active}
                        onClick={() =>
                          setDraft(prev => ({
                            ...prev,
                            appearance: { ...prev.appearance, theme: opt.value },
                          }))
                        }
                      >
                        {opt.label}
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Row 2: Format ekspor default */}
              <div className="hf-set-list-row">
                <span className="hf-set-row-label">Format ekspor default</span>
                <div className="hf-set-segmented hf-set-seg-export" role="group" aria-label="Format ekspor default">
                  {(
                    [
                      { value: 'cbz', label: 'CBZ' },
                      { value: 'psd', label: 'PSD' },
                      { value: 'png', label: 'PNG' },
                    ] as const
                  ).map(opt => {
                    const active = draft.appearance.defaultExportFormat === opt.value;
                    return (
                      <button
                        key={opt.value}
                        type="button"
                        className={`hf-set-seg-btn ${active ? 'is-active' : ''}`}
                        aria-pressed={active}
                        onClick={() =>
                          setDraft(prev => ({
                            ...prev,
                            appearance: { ...prev.appearance, defaultExportFormat: opt.value },
                          }))
                        }
                      >
                        {opt.label}
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Row 3: Folder tujuan */}
              <div className="hf-set-list-row">
                <span className="hf-set-row-label">Folder tujuan</span>
                <div className="hf-set-folder-ctrl">
                  <span className="hf-set-folder-path" title={draft.appearance.exportFolder}>
                    {draft.appearance.exportFolder}
                  </span>
                  <button
                    type="button"
                    className="hf-set-btn hf-set-btn-secondary hf-set-folder-btn"
                    onClick={() => void handlePickFolder()}
                  >
                    Ubah
                  </button>
                </div>
              </div>

              {/* Row 4: Bahasa antarmuka */}
              <div className="hf-set-list-row" data-settings-popover-root="true">
                <span className="hf-set-row-label">Bahasa antarmuka</span>
                <div className="hf-set-dropdown-wrap hf-set-ui-lang-wrap">
                  <button
                    type="button"
                    className="hf-set-select-trigger"
                    aria-haspopup="listbox"
                    aria-expanded={openPopover === 'uiLanguage'}
                    onClick={event => togglePopover('uiLanguage', event.currentTarget)}
                  >
                    <span className="hf-set-select-value">{activeUiLang.label}</span>
                    <ChevronDown size={14} strokeWidth={1.5} className="hf-set-chevron" />
                  </button>
                  {openPopover === 'uiLanguage' && (
                    <SettingsPopover
                      anchorEl={popoverAnchorEl}
                      role="listbox"
                      ariaLabel="Pilih bahasa antarmuka"
                    >
                      {UI_LANGUAGE_OPTIONS.map(opt => {
                        const selected = opt.value === draft.appearance.uiLanguage;
                        return (
                          <button
                            key={opt.value}
                            type="button"
                            role="option"
                            aria-selected={selected}
                            className={`hf-set-popover-item ${selected ? 'is-selected' : ''}`}
                            onClick={() => {
                              setDraft(prev => ({
                                ...prev,
                                appearance: { ...prev.appearance, uiLanguage: opt.value },
                              }));
                              setOpenPopover(null);
                            }}
                          >
                            <span className="hf-set-popover-item-title">{opt.label}</span>
                            {selected && <Check size={14} strokeWidth={1.5} className="hf-set-check" />}
                          </button>
                        );
                      })}
                    </SettingsPopover>
                  )}
                </div>
              </div>

              {/* Row 5: Auto-Save (.yui) interval dropdown */}
              <div className="hf-set-list-row" data-settings-popover-root="true">
                <div className="hf-set-adv-copy">
                  <span className="hf-set-row-label">Auto-Save (.yui)</span>
                  <span className="hf-set-row-desc">
                    Simpan snapshot pemulihan sesi proyek secara otomatis di latar belakang
                  </span>
                </div>
                <div className="hf-set-dropdown-wrap hf-set-autosave-wrap">
                  <button
                    type="button"
                    className="hf-set-select-trigger"
                    aria-haspopup="listbox"
                    aria-expanded={openPopover === 'autosave'}
                    onClick={event => togglePopover('autosave', event.currentTarget)}
                  >
                    <span className="hf-set-select-value">
                      {(AUTO_SAVE_INTERVAL_OPTIONS.find(o => o.value === (draft.appearance.autoSaveIntervalSec ?? 180)) ?? AUTO_SAVE_INTERVAL_OPTIONS[2]).label}
                    </span>
                    <ChevronDown size={14} strokeWidth={1.5} className="hf-set-chevron" />
                  </button>
                  {openPopover === 'autosave' && (
                    <SettingsPopover
                      anchorEl={popoverAnchorEl}
                      role="listbox"
                      ariaLabel="Pilih interval Auto-Save"
                    >
                      {AUTO_SAVE_INTERVAL_OPTIONS.map(opt => {
                        const selected = opt.value === (draft.appearance.autoSaveIntervalSec ?? 180);
                        return (
                          <button
                            key={opt.value}
                            type="button"
                            role="option"
                            aria-selected={selected}
                            className={`hf-set-popover-item hf-set-autosave-item ${selected ? 'is-selected' : ''}`}
                            onClick={() => {
                              setDraft(prev => ({
                                ...prev,
                                appearance: { ...prev.appearance, autoSaveIntervalSec: opt.value },
                              }));
                              setOpenPopover(null);
                            }}
                          >
                            <span className="hf-set-popover-item-title">{opt.label}</span>
                            {selected && <Check size={14} strokeWidth={1.5} className="hf-set-check" />}
                          </button>
                        );
                      })}
                    </SettingsPopover>
                  )}
                </div>
              </div>
            </div>
          </section>

          <hr className="hf-set-divider" />

          {/* SECTION 5 — LANJUTAN (Auto-Fit default, Atur pintasan, Tentang) */}
          <section id="section-advanced" className="hf-set-section hf-set-section-last" aria-label="Pengaturan lanjutan">
            {!advancedOpen ? (
              <button
                type="button"
                data-section-first-control="advanced"
                className="hf-set-adv-trigger"
                aria-expanded={false}
                onClick={() => setAdvancedOpen(true)}
              >
                <span className="hf-set-adv-trigger-left">
                  <SlidersHorizontal size={16} strokeWidth={1.5} className="hf-set-muted-icon" />
                  <span className="hf-set-adv-trigger-copy">
                    <span
                      id="set-sec-advanced"
                      className={`hf-set-adv-title ${flashedSection === 'advanced' ? 'is-highlighted' : ''}`}
                    >
                      Lanjutan
                    </span>
                    <span className="hf-set-adv-hint">
                      Auto-Fit default, Pintasan keyboard, Tentang YuchiVers
                    </span>
                  </span>
                </span>
                <ChevronDown size={14} strokeWidth={1.5} className="hf-set-chevron" />
              </button>
            ) : (
              <div className="hf-set-adv-card">
                <button
                  type="button"
                  className="hf-set-adv-card-header"
                  aria-expanded={true}
                  onClick={() => setAdvancedOpen(false)}
                >
                  <span className="hf-set-adv-trigger-left">
                    <SlidersHorizontal size={15} strokeWidth={1.5} className="hf-set-muted-icon" />
                    <span
                      id="set-sec-advanced"
                      className={`hf-set-adv-title ${flashedSection === 'advanced' ? 'is-highlighted' : ''}`}
                    >
                      Lanjutan
                    </span>
                  </span>
                  <ChevronDown size={16} strokeWidth={1.5} className="hf-set-chevron is-open" />
                </button>

                <div className="hf-set-adv-body">
                  {/* 1. Auto-Fit default (Neutral ON Toggle) */}
                  <div className="hf-set-adv-row">
                    <div className="hf-set-adv-copy">
                      <span className="hf-set-row-label">Auto-Fit default</span>
                      <span className="hf-set-row-desc">
                        Sesuaikan ukuran teks otomatis agar pas di dalam bubble
                      </span>
                    </div>
                    <button
                      type="button"
                      role="switch"
                      data-section-first-control="advanced"
                      aria-label="Auto-Fit default"
                      aria-checked={draft.typography.autoFitDefault}
                      className={`hf-set-toggle ${draft.typography.autoFitDefault ? 'is-on' : ''}`}
                      onClick={() =>
                        setDraft(prev => ({
                          ...prev,
                          typography: {
                            ...prev.typography,
                            autoFitDefault: !prev.typography.autoFitDefault,
                          },
                        }))
                      }
                    >
                      <span className="hf-set-toggle-knob" />
                    </button>
                  </div>

                  {/* 2. Pintasan keyboard -> Sub-dialog 05.1g */}
                  <div className="hf-set-adv-row">
                    <div className="hf-set-adv-copy">
                      <span className="hf-set-row-label">Pintasan keyboard</span>
                      <span className="hf-set-row-desc">
                        Sesuaikan tombol cepat untuk alat &amp; aksi studio
                      </span>
                    </div>
                    <button
                      type="button"
                      className="hf-set-btn hf-set-btn-secondary"
                      onClick={() => setActiveSubDialog('shortcuts')}
                    >
                      Atur pintasan...
                    </button>
                  </div>

                  {/* 3. Cache & Penyimpanan */}
                  <div className="hf-set-adv-row">
                    <div className="hf-set-adv-copy">
                      <span className="hf-set-row-label">Cache lokal</span>
                      <span className="hf-set-row-desc">
                        {cacheInfo
                          ? `Total ${formatCacheBytes(cacheInfo.totalBytes)} (impor: ${formatCacheBytes(cacheInfo.recentImportsBytes)}, autosave: ${formatCacheBytes(cacheInfo.autosaveBytes)})`
                          : 'Salinan impor sementara & snapshot autosave'}
                        {cacheNotice ? ` · ${cacheNotice}` : ''}
                      </span>
                    </div>
                    <button
                      type="button"
                      className="hf-set-btn hf-set-btn-secondary"
                      disabled={!props.api || cacheBusy}
                      onClick={() => void handleClearCache()}
                    >
                      {cacheBusy ? (
                        <Loader2 size={13} strokeWidth={1.5} className="hf-set-spin" />
                      ) : (
                        <Trash2 size={13} strokeWidth={1.5} />
                      )}
                      <span>{cacheBusy ? 'Membersihkan...' : 'Bersihkan cache'}</span>
                    </button>
                  </div>

                  {/* 4. Tentang YuchiVers & Changelog */}
                  <div className="hf-set-adv-row hf-set-adv-about" style={{ flexDirection: 'column', alignItems: 'stretch', gap: 10 }}>
                    <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 12 }}>
                      <div className="hf-set-adv-copy">
                        <span className="hf-set-row-label">Tentang YuchiVers</span>
                        <span className="hf-set-about-meta">
                          v{appVersion} · by Bagas · Local-first Rust + ONNX
                        </span>
                      </div>
                      <button
                        type="button"
                        className="hf-set-btn hf-set-btn-secondary"
                        aria-expanded={changelogOpen}
                        onClick={() => setChangelogOpen(v => !v)}
                      >
                        <span>{changelogOpen ? 'Tutup changelog' : 'Lihat changelog'}</span>
                      </button>
                    </div>
                    {changelogOpen && (
                      <div
                        style={{
                          padding: '10px 12px',
                          borderRadius: 8,
                          background: 'var(--bg-canvas)',
                          border: '1px solid var(--border-subtle)',
                          display: 'flex',
                          flexDirection: 'column',
                          gap: 10,
                          maxHeight: 220,
                          overflowY: 'auto',
                        }}
                      >
                        {APP_CHANGELOG.map(rel => (
                          <div key={rel.version} style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                            <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                              <span style={{ fontFamily: 'var(--font-mono)', fontSize: 11, fontWeight: 600, color: 'var(--text-primary)' }}>
                                v{rel.version}
                              </span>
                              <span style={{ fontSize: 11, color: 'var(--text-secondary)' }}>{rel.summary}</span>
                            </div>
                            <ul style={{ margin: 0, paddingLeft: 16, fontSize: 11, lineHeight: '16px', color: 'var(--text-muted)' }}>
                              {rel.items.map(item => (
                                <li key={item}>{item}</li>
                              ))}
                            </ul>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
              </div>
            )}
          </section>
        </div>

        {/* STICKY FOOTER (52px) */}
        <div className="hf-set-footer">
          <div className="hf-set-footer-status" role="status" aria-live="polite">
            {dirtyCount > 0 ? (
              <>
                <span className="hf-set-dirty-dot" aria-hidden="true" />
                <span className="hf-set-dirty-text">{dirtyCount} perubahan belum disimpan</span>
              </>
            ) : (
              <>
                <Check size={14} strokeWidth={1.5} className="hf-set-saved-icon" aria-hidden="true" />
                <span className="hf-set-saved-text">Semua perubahan tersimpan</span>
              </>
            )}
          </div>

          <div className="hf-set-footer-actions">
            <button
              type="button"
              className="hf-set-btn hf-set-btn-ghost"
              disabled={saving}
              onClick={handleClose}
            >
              <span>Batal</span>
              <kbd className="hf-set-kbd">Esc</kbd>
            </button>
            <button
              type="button"
              className="hf-set-btn hf-set-btn-primary"
              disabled={saving || dirtyCount === 0}
              onClick={() => void handleSave()}
            >
              {saving && <Loader2 size={13} strokeWidth={1.5} className="hf-set-spin" />}
              <span>{saving ? 'Menyimpan...' : 'Simpan'}</span>
              <kbd className="hf-set-kbd on-primary">Ctrl+↵</kbd>
            </button>
          </div>
        </div>
      </div>

      {/* SUB-DIALOG 05.1f: Editor prompt (520×540) */}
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

      {/* SUB-DIALOG 05.1g: Atur pintasan (520×540) */}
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

function parseExportPageRange(expr: string, total: number): number[] {
  const picked = new Set<number>();
  for (const part of expr.split(',')) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    if (trimmed.includes('-')) {
      const [aRaw, bRaw] = trimmed.split('-', 2);
      const a = Number.parseInt(aRaw.trim(), 10);
      const b = Number.parseInt(bRaw.trim(), 10);
      if (Number.isFinite(a) && Number.isFinite(b)) {
        const lo = Math.max(1, Math.min(a, b));
        const hi = Math.min(total, Math.max(a, b));
        for (let p = lo; p <= hi; p++) picked.add(p);
      }
    } else {
      const n = Number.parseInt(trimmed, 10);
      if (Number.isFinite(n) && n >= 1 && n <= total) picked.add(n);
    }
  }
  return Array.from(picked).sort((a, b) => a - b);
}

function formatExportPageRange(pages: number[]): string {
  if (!pages.length) return '';
  const sorted = Array.from(new Set(pages)).sort((a, b) => a - b);
  const parts: string[] = [];
  let start = sorted[0];
  let prev = sorted[0];
  for (let i = 1; i < sorted.length; i++) {
    const cur = sorted[i];
    if (cur === prev + 1) {
      prev = cur;
    } else {
      parts.push(start === prev ? `${start}` : `${start}-${prev}`);
      start = cur;
      prev = cur;
    }
  }
  parts.push(start === prev ? `${start}` : `${start}-${prev}`);
  return parts.join(', ');
}

export type ExportBatchFormat = 'folder-jpg' | 'folder-png' | 'cbz-jpg' | 'cbz-png' | 'pdf' | 'zip-png' | 'psd' | 'krita' | 'yuipack';

interface ExportBatchPreset {
  id: string;
  name: string;
  formats: ExportBatchFormat[];
  builtin?: boolean;
}

const EXPORT_PRESET_STORAGE_KEY = 'yuchi-export-batch-presets-v1';

const BUILTIN_EXPORT_PRESETS: ExportBatchPreset[] = [
  { id: 'web-jpg', name: 'Rilis Web (Folder JPG)', formats: ['folder-jpg'], builtin: true },
  { id: 'reader-cbz', name: 'Arsip Pembaca (CBZ JPG)', formats: ['cbz-jpg'], builtin: true },
  { id: 'full-pack', name: 'Paket Lengkap (JPG + CBZ + PSD)', formats: ['folder-jpg', 'cbz-jpg', 'psd'], builtin: true },
  { id: 'layered-pack', name: 'Edit Lanjutan (Krita + PSD)', formats: ['krita', 'psd'], builtin: true },
];

const EXPORT_FORMAT_LABELS: Record<ExportBatchFormat, string> = {
  'folder-jpg': 'Folder JPG',
  'folder-png': 'Folder PNG',
  'cbz-jpg': 'CBZ (JPG)',
  'cbz-png': 'CBZ (PNG)',
  pdf: 'PDF',
  'zip-png': 'ZIP (PNG)',
  psd: 'PSD',
  krita: 'Krita (.ora)',
  yuipack: 'Paket (.yuipack)',
};

function loadCustomExportPresets(): ExportBatchPreset[] {
  try {
    const raw = localStorage.getItem(EXPORT_PRESET_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

export function QuickExportDialog({
  onClose,
  onExport,
  width,
  height,
  busy,
  typographyNotice,
  chapterCount,
  currentPageNumber,
  onExportPages,
  onExportZip,
  onExportCbz,
  onExportPdf,
  onExportKrita,
  onExportPsd,
  onExportYuiPack,
  onRunExportPreset,
}: {
  chapterCount?: number;
  currentPageNumber?: number;
  onExportPages?: (kind: 'png' | 'jpeg', range?: string) => void;
  onExportZip?: (kind: 'png' | 'jpeg', range?: string) => void;
  onExportCbz?: (kind: 'png' | 'jpeg', range?: string) => void;
  onExportPdf?: (scope: 'page' | 'chapter', range?: string) => void;
  onExportKrita?: (scope: 'page' | 'chapter', range?: string) => void;
  onExportPsd?: (scope: 'page' | 'chapter', range?: string) => void;
  onExportYuiPack?: (range?: string) => void;
  onRunExportPreset?: (formats: ExportBatchFormat[], range?: string, presetName?: string) => void;
  typographyNotice?: ReactNode;
  onClose: () => void;
  onExport: (kind: 'png' | 'jpeg') => void;
  width: number;
  height: number;
  busy: boolean;
}) {
  const totalPages = Math.max(1, chapterCount ?? 1);
  const hasMultiplePages = totalPages > 1;
  const [pageMode, setPageMode] = useState<'all' | 'custom'>('all');
  const [customPresets, setCustomPresets] = useState<ExportBatchPreset[]>(() => loadCustomExportPresets());
  const [creatingPreset, setCreatingPreset] = useState(false);
  const [newPresetName, setNewPresetName] = useState('');
  const [newPresetFormats, setNewPresetFormats] = useState<ExportBatchFormat[]>(['folder-jpg', 'cbz-jpg']);
  const allPresets = useMemo(() => [...BUILTIN_EXPORT_PRESETS, ...customPresets], [customPresets]);

  const togglePresetFormat = (fmt: ExportBatchFormat) => {
    setNewPresetFormats(prev =>
      prev.includes(fmt) ? prev.filter(f => f !== fmt) : [...prev, fmt]
    );
  };

  const saveCustomPreset = () => {
    const clean = newPresetName.trim();
    if (!clean || newPresetFormats.length === 0) return;
    const next: ExportBatchPreset[] = [
      ...customPresets,
      { id: `exp_${Date.now().toString(36)}`, name: clean, formats: newPresetFormats },
    ];
    setCustomPresets(next);
    try {
      localStorage.setItem(EXPORT_PRESET_STORAGE_KEY, JSON.stringify(next));
    } catch {}
    setNewPresetName('');
    setCreatingPreset(false);
  };

  const deleteCustomPreset = (id: string) => {
    const next = customPresets.filter(p => p.id !== id);
    setCustomPresets(next);
    try {
      localStorage.setItem(EXPORT_PRESET_STORAGE_KEY, JSON.stringify(next));
    } catch {}
  };
  const [rangeInput, setRangeInput] = useState(() =>
    currentPageNumber && currentPageNumber >= 1 && currentPageNumber <= totalPages
      ? String(currentPageNumber)
      : '1',
  );
  const selectedPages = useMemo(
    () => (pageMode === 'custom' ? parseExportPageRange(rangeInput, totalPages) : []),
    [pageMode, rangeInput, totalPages],
  );
  const effectiveRange =
    hasMultiplePages && pageMode === 'custom' ? formatExportPageRange(selectedPages) : undefined;
  const batchDisabled = busy || (hasMultiplePages && pageMode === 'custom' && selectedPages.length === 0);
  const pkgScope: 'page' | 'chapter' = hasMultiplePages ? 'chapter' : 'page';
  const showLayeredSection = Boolean(onExportKrita || onExportPsd);
  const showPackageSection = Boolean(
    onExportCbz || onExportPdf || onExportZip || (hasMultiplePages && onExportPages),
  );

  const togglePagePill = (pageNum: number) => {
    const next = new Set(selectedPages);
    if (next.has(pageNum)) next.delete(pageNum);
    else next.add(pageNum);
    setRangeInput(formatExportPageRange(Array.from(next)));
  };

  const batchLabelSuffix =
    hasMultiplePages && pageMode === 'custom'
      ? selectedPages.length > 0
        ? `${selectedPages.length} halaman: ${effectiveRange}`
        : 'pilih min. 1 halaman'
      : `${totalPages} pages`;

  return (
    <ModalFrame title="Export Output" onClose={onClose} className="atelier-settings-modal">
      <div className="w-[460px] max-w-[94vw] max-h-[calc(100dvh-44px)] bg-[#13161E] border border-[#232730] rounded-xl shadow-2xl overflow-hidden flex flex-col text-[#F3F4F6]">
        <div className="h-[46px] px-4 border-b border-[#20242F] flex items-center justify-between bg-[#111319] shrink-0">
          <h2 className="text-[13px] font-semibold m-0">Export Result</h2>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close Export"
            className="w-7 h-7 rounded-md grid place-items-center text-[#8A909E] hover:text-white hover:bg-[#1E222D] bg-transparent border-0 cursor-pointer"
          >
            <X size={15} />
          </button>
        </div>
        <div className="p-4 flex flex-col gap-3 overflow-y-auto overscroll-contain min-h-0">
          <p className="text-[12px] text-[#9CA3AF] m-0">
            Bake cleaned background + all visible translation typography layers at native resolution (
            <strong className="text-[#E5E7EB] font-mono">{width} × {height}</strong>).
          </p>
          {typographyNotice}
          <div className="flex flex-col gap-1.5">
            <span className="text-[10px] font-bold uppercase tracking-[0.08em] text-[#8A909E]">Current Page (Flat)</span>
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={() => onExport('png')}
                className="h-9 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] disabled:opacity-50 text-[var(--on-accent)] text-[12px] font-semibold flex items-center justify-center gap-1.5 border-0 cursor-pointer"
              >
                <Download size={14} /> Export .PNG
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => onExport('jpeg')}
                className="h-9 rounded-md bg-[#1A1E28] hover:bg-[#232836] disabled:opacity-50 border border-[#2C3242] text-[#E5E7EB] text-[12px] font-medium flex items-center justify-center gap-1.5 cursor-pointer"
              >
                <Download size={14} /> Export .JPG
              </button>
            </div>
          </div>

          {hasMultiplePages && (
            <div className="flex flex-col gap-2 pt-2.5 border-t border-[#20242F]">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[10px] font-bold uppercase tracking-[0.08em] text-[#8A909E]">
                  Cakupan Halaman Batch
                </span>
                <div className="inline-flex rounded-md bg-[#0E1017] border border-[#232734] p-0.5">
                  <button
                    type="button"
                    onClick={() => setPageMode('all')}
                    className={`px-2.5 h-6 rounded text-[11px] font-medium border-0 cursor-pointer transition-colors ${
                      pageMode === 'all'
                        ? 'bg-[var(--accent)] text-[var(--on-accent)]'
                        : 'bg-transparent text-[#9CA3AF] hover:text-white'
                    }`}
                  >
                    Semua ({totalPages})
                  </button>
                  <button
                    type="button"
                    onClick={() => setPageMode('custom')}
                    className={`px-2.5 h-6 rounded text-[11px] font-medium border-0 cursor-pointer transition-colors ${
                      pageMode === 'custom'
                        ? 'bg-[var(--accent)] text-[var(--on-accent)]'
                        : 'bg-transparent text-[#9CA3AF] hover:text-white'
                    }`}
                  >
                    Pilih Halaman
                  </button>
                </div>
              </div>

              {pageMode === 'custom' && (
                <div className="flex flex-col gap-2 p-2.5 rounded-lg bg-[#0F1219] border border-[#232734]">
                  <div className="flex items-center gap-1.5">
                    <input
                      type="text"
                      value={rangeInput}
                      onChange={e => setRangeInput(e.target.value)}
                      placeholder="Contoh: 3, 6 atau 1-4, 8"
                      aria-label="Pilih nomor halaman ekspor"
                      className="flex-1 h-8 px-2.5 rounded-md bg-[#161A24] border border-[#2B3040] text-[12px] text-[#F3F4F6] font-mono outline-none focus:border-[var(--accent)]"
                    />
                    {currentPageNumber && (
                      <button
                        type="button"
                        onClick={() => setRangeInput(String(currentPageNumber))}
                        className="h-8 px-2 rounded-md bg-[#1A1E28] hover:bg-[#232836] border border-[#2C3242] text-[10.5px] text-[#CBD5E1] cursor-pointer shrink-0"
                        title="Hanya halaman aktif saat ini"
                      >
                        Hal. {currentPageNumber}
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => setRangeInput('')}
                      className="h-8 px-2 rounded-md bg-[#1A1E28] hover:bg-[#232836] border border-[#2C3242] text-[10.5px] text-[#9CA3AF] hover:text-white cursor-pointer shrink-0"
                      title="Kosongkan pilihan"
                    >
                      Reset
                    </button>
                  </div>

                  {totalPages <= 60 && (
                    <div className="flex flex-wrap gap-1 max-h-[84px] overflow-y-auto pr-0.5">
                      {Array.from({ length: totalPages }, (_, idx) => {
                        const pageNum = idx + 1;
                        const active = selectedPages.includes(pageNum);
                        return (
                          <button
                            key={pageNum}
                            type="button"
                            onClick={() => togglePagePill(pageNum)}
                            aria-pressed={active}
                            className={`min-w-[28px] h-6 px-1.5 rounded text-[11px] font-mono border cursor-pointer transition-colors ${
                              active
                                ? 'bg-[var(--accent)]/20 border-[var(--accent)] text-white font-semibold'
                                : 'bg-[#151923] border-[#262B3A] text-[#8A909E] hover:text-white hover:border-[#3A4154]'
                            }`}
                          >
                            {pageNum}
                          </button>
                        );
                      })}
                    </div>
                  )}

                  <span className={`text-[11px] ${selectedPages.length > 0 ? 'text-[#9CA3AF]' : 'text-[#F59E0B]'}`}>
                    {selectedPages.length > 0
                      ? `${selectedPages.length} halaman dipilih (${effectiveRange}). Berlaku untuk semua tombol ekspor batch di bawah.`
                      : 'Masukkan atau klik minimal 1 nomor halaman (mis. 3, 6 atau 1-4).'}
                  </span>
                </div>
              )}
            </div>
          )}

          {onRunExportPreset && (
            <div className="flex flex-col gap-1.5 pt-2.5 border-t border-[#20242F]">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[10px] font-bold uppercase tracking-[0.08em] text-[#8A909E]">
                  Preset Export Batch (1 Klik)
                </span>
                <button
                  type="button"
                  onClick={() => setCreatingPreset(v => !v)}
                  className="text-[10.5px] text-[#9CA3AF] hover:text-white bg-transparent border-0 cursor-pointer p-0"
                >
                  {creatingPreset ? 'Batal' : '+ Buat Preset'}
                </button>
              </div>
              {creatingPreset && (
                <div className="p-2.5 rounded-lg bg-[#0F1219] border border-[#232734] flex flex-col gap-2">
                  <input
                    type="text"
                    value={newPresetName}
                    onChange={e => setNewPresetName(e.target.value)}
                    placeholder="Nama preset (mis. Rilis Web + PDF)"
                    className="h-7 px-2 rounded-md bg-[#161A24] border border-[#2B3040] text-[11.5px] text-white outline-none focus:border-[var(--accent)]"
                  />
                  <div className="flex flex-wrap gap-1">
                    {(Object.keys(EXPORT_FORMAT_LABELS) as ExportBatchFormat[]).map(fmt => {
                      const on = newPresetFormats.includes(fmt);
                      return (
                        <button
                          key={fmt}
                          type="button"
                          onClick={() => togglePresetFormat(fmt)}
                          className={`px-2 h-6 rounded text-[10.5px] border cursor-pointer ${
                            on
                              ? 'bg-[var(--accent)]/20 border-[var(--accent)] text-white font-medium'
                              : 'bg-[#151923] border-[#262B3A] text-[#9CA3AF]'
                          }`}
                        >
                          {EXPORT_FORMAT_LABELS[fmt]}
                        </button>
                      );
                    })}
                  </div>
                  <button
                    type="button"
                    disabled={!newPresetName.trim() || newPresetFormats.length === 0}
                    onClick={saveCustomPreset}
                    className="h-7 rounded-md bg-[var(--accent)] disabled:opacity-40 text-[var(--on-accent)] text-[11px] font-semibold border-0 cursor-pointer"
                  >
                    Simpan Preset
                  </button>
                </div>
              )}
              <div className="flex flex-col gap-1.5">
                {allPresets.map(preset => (
                  <div key={preset.id} className="flex items-center gap-1.5">
                    <button
                      type="button"
                      disabled={batchDisabled}
                      onClick={() => onRunExportPreset(preset.formats, effectiveRange, preset.name)}
                      className="flex-1 h-8 px-2.5 rounded-md bg-[#161B26] hover:bg-[#1F2636] disabled:opacity-50 border border-[#2C3242] text-[#E5E7EB] text-[11.5px] font-medium flex items-center justify-between gap-2 cursor-pointer"
                    >
                      <span className="truncate">{preset.name}</span>
                      <span className="text-[10px] font-mono text-[#8A909E] shrink-0">
                        {preset.formats.map(f => EXPORT_FORMAT_LABELS[f]).join(' + ')}
                      </span>
                    </button>
                    {!preset.builtin && (
                      <button
                        type="button"
                        aria-label={`Hapus preset ${preset.name}`}
                        onClick={() => deleteCustomPreset(preset.id)}
                        className="h-8 w-7 rounded-md grid place-items-center bg-[#161A24] hover:bg-[#2A1D24] border border-[#262B3A] text-[#8A909E] hover:text-[#FB7185] cursor-pointer"
                      >
                        <Trash2 size={12} />
                      </button>
                    )}
                  </div>
                ))}
              </div>
            </div>
          )}

          {showLayeredSection && (
            <div className="flex flex-col gap-1.5 pt-2.5 border-t border-[#20242F]">
              <span className="text-[10px] font-bold uppercase tracking-[0.08em] text-[#8A909E]">
                Layered Editor (Krita &amp; Photoshop)
              </span>
              <div className="grid grid-cols-2 gap-2">
                {onExportKrita && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => onExportKrita('page')}
                    title="Export native OpenRaster (.ora) with 4 editable layers for Krita (Original, Cleaned, Typeset, SFX)"
                    className="h-9 rounded-md bg-[#161B26] hover:bg-[#1F2636] disabled:opacity-50 border border-[#38BDF8]/35 text-[#E0F2FE] text-[11.5px] font-semibold flex items-center justify-center gap-1.5 cursor-pointer"
                  >
                    <Layers size={14} className="text-[#38BDF8]" /> Krita (.ora)
                  </button>
                )}
                {onExportPsd && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => onExportPsd('page')}
                    title="Export layered .PSD compatible with Krita, Photopea, Clip Studio Paint & Photoshop"
                    className="h-9 rounded-md bg-[#1A1E28] hover:bg-[#232836] disabled:opacity-50 border border-[#2C3242] text-[#E5E7EB] text-[11.5px] font-medium flex items-center justify-center gap-1.5 cursor-pointer"
                  >
                    <Layers size={14} className="text-[#A78BFA]" /> Layered .PSD
                  </button>
                )}
              </div>
              {hasMultiplePages && (
                <div className="grid grid-cols-2 gap-2">
                  {onExportKrita && (
                    <button
                      type="button"
                      disabled={batchDisabled}
                      onClick={() => onExportKrita('chapter', effectiveRange)}
                      className="h-7 rounded-md bg-[#12151D] hover:bg-[#1C212E] disabled:opacity-50 border border-[#232734] text-[#9CA3AF] hover:text-white text-[10.5px] font-medium flex items-center justify-center gap-1 cursor-pointer"
                    >
                      <Layers size={12} /> {pageMode === 'custom' ? 'Selected Krita (.zip)' : 'All Pages Krita (.zip)'}
                    </button>
                  )}
                  {onExportPsd && (
                    <button
                      type="button"
                      disabled={batchDisabled}
                      onClick={() => onExportPsd('chapter', effectiveRange)}
                      className="h-7 rounded-md bg-[#12151D] hover:bg-[#1C212E] disabled:opacity-50 border border-[#232734] text-[#9CA3AF] hover:text-white text-[10.5px] font-medium flex items-center justify-center gap-1 cursor-pointer"
                    >
                      <Layers size={12} /> {pageMode === 'custom' ? 'Selected .PSD (.zip)' : 'All Pages .PSD (.zip)'}
                    </button>
                  )}
                </div>
              )}
            </div>
          )}

          {showPackageSection && (
            <div className="flex flex-col gap-1.5 pt-2.5 border-t border-[#20242F]">
              <span className="text-[10px] font-bold uppercase tracking-[0.08em] text-[#8A909E]">
                {hasMultiplePages ? `Comic / Document Package (${batchLabelSuffix})` : 'Comic / Document Package'}
              </span>
              <div className="grid grid-cols-2 gap-2">
                {onExportCbz && (
                  <button
                    type="button"
                    disabled={batchDisabled}
                    onClick={() => onExportCbz('png', effectiveRange)}
                    className="h-8 rounded-md bg-[#1A1E28] hover:bg-[#232836] disabled:opacity-50 border border-[#2C3242] text-[#E5E7EB] text-[11px] font-medium flex items-center justify-center gap-1.5 cursor-pointer"
                  >
                    <FileArchive size={13} className="text-[#F59E0B]" /> Export .CBZ
                  </button>
                )}
                {onExportPdf && (
                  <button
                    type="button"
                    disabled={batchDisabled}
                    onClick={() => onExportPdf(pkgScope, effectiveRange)}
                    className="h-8 rounded-md bg-[#1A1E28] hover:bg-[#232836] disabled:opacity-50 border border-[#2C3242] text-[#E5E7EB] text-[11px] font-medium flex items-center justify-center gap-1.5 cursor-pointer"
                  >
                    <FileText size={13} className="text-[#FB7185]" /> Export .PDF
                  </button>
                )}
                {onExportZip && (
                  <button
                    type="button"
                    disabled={batchDisabled}
                    onClick={() => onExportZip('png', effectiveRange)}
                    className="h-8 rounded-md bg-[#1A1E28] hover:bg-[#232836] disabled:opacity-50 border border-[#2C3242] text-[#E5E7EB] text-[11px] font-medium flex items-center justify-center gap-1.5 cursor-pointer"
                  >
                    <Download size={13} /> Download .ZIP (PNG)
                  </button>
                )}
                {hasMultiplePages && onExportPages && (
                  <button
                    type="button"
                    disabled={batchDisabled}
                    onClick={() => onExportPages('png', effectiveRange)}
                    className="h-8 rounded-md bg-[#1A1E28] hover:bg-[#232836] disabled:opacity-50 border border-[#2C3242] text-[#E5E7EB] text-[11px] font-medium flex items-center justify-center gap-1.5 cursor-pointer"
                  >
                    <Download size={13} /> Export to Folder
                  </button>
                )}
              </div>
              {onExportYuiPack && (
                <button
                  type="button"
                  disabled={batchDisabled}
                  onClick={() => onExportYuiPack(effectiveRange)}
                  title="Simpan seluruh halaman proyek (gambar asli, clean, mask, teks, typesetting) dalam 1 berkas .yuipack agar mudah dipindah atau dibagikan"
                  className="h-8 mt-1 rounded-md bg-[#161B26] hover:bg-[#1F2636] disabled:opacity-50 border border-[var(--accent)]/40 text-[#E5E7EB] text-[11.5px] font-medium flex items-center justify-center gap-1.5 cursor-pointer"
                >
                  <FileArchive size={13} className="text-[var(--accent)]" /> Paket Proyek Chapter (.yuipack)
                </button>
              )}
            </div>
          )}
        </div>
      </div>
    </ModalFrame>
  );
}
