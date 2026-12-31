import { useMemo, useRef, useState, type RefObject } from 'react';
import {
  ChevronDown,
  Copy,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  Loader2,
  MoreHorizontal,
  Pencil,
  RefreshCw,
  Trash2,
  Upload,
} from 'lucide-react';
import { openExternalUrl, type SystemCacheInfo } from '../../api';
import { MangaCleanLogo } from '../YuchiCleanIcons';
import type { AtelierSettings, StylePreset } from '../../utils/settingsStorage';
import type { ApiKeyStatus, TranslationSettings } from '../PreferencesDialog';
import {
  Button,
  MenuPopover,
  SegmentedControl,
  Select,
  SettingRow,
  SettingsSection,
  StatusBadge,
  Switch,
  Toast,
  type SelectOption,
} from './SettingsPrimitives';

export type SupportedProvider = 'gemini' | 'openai' | 'deepseek';

export const PROVIDER_SEGMENTS: ReadonlyArray<{ value: SupportedProvider; label: string }> = [
  { value: 'gemini', label: 'Gemini' },
  { value: 'openai', label: 'OpenAI' },
  { value: 'deepseek', label: 'DeepSeek' },
];

export const PROVIDER_KEY_URLS: Record<SupportedProvider, string> = {
  gemini: 'https://aistudio.google.com/apikey',
  openai: 'https://platform.openai.com/api-keys',
  deepseek: 'https://platform.deepseek.com/api_keys',
};

export const TARGET_LANGUAGE_OPTIONS: ReadonlyArray<SelectOption<string>> = [
  { value: 'JA → ID', label: 'Indonesia (ID)', searchText: 'Jepang Indonesia id' },
  { value: 'JA → EN', label: 'English (EN)', searchText: 'Jepang Inggris English en' },
];

export const UI_LANGUAGE_OPTIONS: ReadonlyArray<SelectOption<'id' | 'en' | 'ja'>> = [
  { value: 'id', label: 'Indonesia' },
  { value: 'en', label: 'English' },
  { value: 'ja', label: '日本語' },
];

export const AUTO_SAVE_INTERVAL_OPTIONS: ReadonlyArray<{
  value: 0 | 90 | 180 | 300 | 600 | 900 | 1800;
  label: string;
}> = [
  { value: 0, label: 'Mati' },
  { value: 90, label: 'Setiap 90 detik' },
  { value: 180, label: 'Setiap 3 menit' },
  { value: 300, label: 'Setiap 5 menit' },
  { value: 600, label: 'Setiap 10 menit' },
  { value: 900, label: 'Setiap 15 menit' },
  { value: 1800, label: 'Setiap 30 menit' },
];

export const EXPORT_FORMAT_DESCRIPTIONS: Record<'cbz' | 'psd' | 'png', string> = {
  cbz: 'Arsip komik (.cbz) ringkas dan siap dibaca langsung di aplikasi pembaca.',
  psd: 'Berkas berlapis (.psd) agar teks dan latar tetap terpisah untuk penyuntingan lanjut.',
  png: 'Gambar satuan (.png) tanpa kompresi untuk kualitas piksel penuh.',
};

export const DETECTION_ENGINES = [
  {
    id: 'majime_v2' as const,
    label: 'MajimeV2 (Default)',
    status: 'Terpasang' as const,
    sizeLabel: '95 MB',
  },
  {
    id: 'shimeji_v1' as const,
    label: 'ShimejiV1 (Bubble)',
    status: 'Terpasang' as const,
    sizeLabel: '78 MB',
  },
  {
    id: 'ogkalu' as const,
    label: 'Ogkalu (Text)',
    status: 'Terpasang' as const,
    sizeLabel: '11 MB',
  },
];

export const INPAINTING_ENGINES = [
  {
    id: 'lama' as const,
    label: 'Auto LaMa (ONNX)',
    status: 'Terpasang' as const,
    sizeLabel: '111 MB',
  },
  {
    id: 'opencv' as const,
    label: 'Solid / Telea Inpaint',
    status: 'Terpasang' as const,
    sizeLabel: 'Bawaan',
  },
];

export interface ManageableModelSpec {
  id: string;
  name: string;
  role: string;
  category: 'Deteksi' | 'OCR' | 'Inpainting';
  sizeLabel: string;
  telemetryKey?: 'yolo' | 'majime' | 'shimeji' | 'ogkalu' | 'inpainter';
  defaultInstalled: boolean;
  requiresGpu: boolean;
}

export const MANAGEABLE_MODELS: ReadonlyArray<ManageableModelSpec> = [
  {
    id: 'majime_v2',
    name: 'MajimeV2',
    role: 'Deteksi balon bicara dan teks bebas (1024px)',
    category: 'Deteksi',
    sizeLabel: '95 MB',
    telemetryKey: 'majime',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'shimeji_v1',
    name: 'ShimejiV1',
    role: 'Deteksi khusus balon bicara presisi tinggi',
    category: 'Deteksi',
    sizeLabel: '78 MB',
    telemetryKey: 'shimeji',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'ogkalu',
    name: 'Ogkalu ONNX v4',
    role: 'Deteksi teks dan SFX ringan',
    category: 'Deteksi',
    sizeLabel: '11 MB',
    telemetryKey: 'ogkalu',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'ppocr_v4_en',
    name: 'PP-OCRv4 English',
    role: 'Pengenalan teks alfabet dan verifikasi pasca-deteksi',
    category: 'OCR',
    sizeLabel: '12 MB',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'windows_ocr',
    name: 'Windows OCR',
    role: 'Pengenalan teks bawaan sistem operasi Windows',
    category: 'OCR',
    sizeLabel: 'Bawaan',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'lama',
    name: 'Auto LaMa (ONNX)',
    role: 'Penghapusan teks dan rekonstruksi latar berbasis neural',
    category: 'Inpainting',
    sizeLabel: '111 MB',
    telemetryKey: 'inpainter',
    defaultInstalled: true,
    requiresGpu: false,
  },
  {
    id: 'opencv',
    name: 'Solid / Telea Inpaint',
    role: 'Penghapusan teks cepat untuk balon polos',
    category: 'Inpainting',
    sizeLabel: 'Bawaan',
    defaultInstalled: true,
    requiresGpu: false,
  },
];

export const FONT_PREVIEW_JP = 'みんなの驚きで土砂降りになった';
export const FONT_PREVIEW_ID_DEFAULT = 'Saking kagetnya semua, turun hujan deras.';

interface ChangelogRelease {
  version: string;
  summary: string;
  baru?: string[];
  ditingkatkan?: string[];
  diperbaiki?: string[];
}

/**
 * Strictly grounded in existing APP_CHANGELOG entries — grouped into
 * "Baru", "Ditingkatkan", and "Diperbaiki" without inventing items.
 */
const APP_CHANGELOG_GROUPED: ReadonlyArray<ChangelogRelease> = [
  {
    version: '1.5.2',
    summary: 'Tema Obsidian Studio Dark, hemat RAM, QA bebas kedip, dan Typography zero-scroll',
    baru: [
      'Tab Tentang khusus dengan informasi perangkat dan catatan rilis.',
      'Tombol toggle panel Pages di bilah atas studio.',
      'Ikon Yuchi pada installer NSIS Windows.',
    ],
    ditingkatkan: [
      'Hemat RAM backend Rust lewat Copy-on-Write, lazy pre-warm, dan auto-unload detektor setelah 5 menit idle.',
      'Tema tunggal Obsidian Studio Dark yang lebih pekat tanpa kabut panel IPS.',
      'Panel Typography berkontras tinggi zero-scroll dengan grid 2 kolom untuk fitur Advanced.',
      'Tampilan Pengaturan lebih ringkas dan bersih.',
    ],
    diperbaiki: [
      'Kedip hitam pada QA Lightbox lewat double-buffered thumbnail, pre-decode HD off-DOM, dan LRU cache.',
      'Presisi 8 handle resize bubble dan lasso serta pemotongan label di panel Pages.',
    ],
  },
  {
    version: '1.5.1',
    summary: 'Lasso Bubble adjustable, kotak deteksi tajam, kanvas lebih mulus, dan panel Pages baru',
    baru: [
      'Alat Lasso (L) membuat kotak penanda adjustable dengan 8 handle dan tombol khusus Hapus Isi Lasso (H).',
      'Dropdown interval Simpan Otomatis (.yui) di Pengaturan.',
    ],
    ditingkatkan: [
      'Kotak deteksi berhalo kontras ganda, handle bulat/kapsul, dan chip ukuran piksel live saat resize.',
      'Pan/zoom kanvas via requestAnimationFrame dan cache JPEG di memori Rust untuk pindah halaman tanpa jeda.',
      'Panel Pages lebih padat dengan indikator aksen kiri, nama file asli, badge progres, dan hover-to-preload.',
    ],
  },
  {
    version: '1.5.0',
    summary: 'Detektor MajimeV2, ShimejiV1, Auto White-Halo, dan Synced Restore',
    baru: [
      'Opsi detektor ShimejiV1 khusus speech bubble dan Auto White-Halo Masking dengan slider Mask Expand (0–12 px).',
      'Kursor cermin sinkron kiri–kanan pada alat Restore serta Split Save (.yui / .yuipack) di bilah atas.',
    ],
    ditingkatkan: [
      'Upgrade detektor default ke MajimeV2 (YOLO26l 1024px) dengan Smart Tiling dan Post-Detection Verification.',
      'Penguncian DevTools/F12 serta optimasi LTO/strip pada build rilis.',
    ],
  },
  {
    version: '1.4.0',
    summary: 'Checklist QA per halaman, scan sisa teks, dan slider Before/After',
    baru: [
      'Checklist QA otomatis lintas halaman (overflow, belum diterjemahkan, font hilang, scan sisa teks Clean) dan status Siap Rilis.',
      'Slider perbandingan Sebelum/Sesudah interaktif pada modal Inspeksi QA 1:1 (Raw ↔ Final dan Raw ↔ Clean).',
    ],
  },
  {
    version: '1.3.2',
    summary: 'Deteksi otomatis cover volume di Rak Studio',
    baru: [
      'Deteksi otomatis gambar cover/poster di folder volume induk untuk ditampilkan di Rak Studio.',
    ],
  },
  {
    version: '1.3.1',
    summary: 'Thumbnail lebih tajam, QA Lightbox HD, dan perbaikan teks Pengaturan',
    ditingkatkan: [
      'Thumbnail Rak Studio & Page Strip ke 600px Lanczos3 dengan auto-refresh cover proyek lama.',
      'QA Lightbox dengan kartu portrait penuh, pratinjau HD 960px, pengatur kolom, dan inspeksi 1:1.',
    ],
    diperbaiki: [
      'Teks terpotong pada keterangan Engine, dropdown model, Uji kalimat, Lanjutan, dan folder ekspor.',
    ],
  },
  {
    version: '1.3.0',
    summary: 'Tategaki vertikal, GPU DirectML, dan paket .yuipack',
    baru: [
      'Teks vertikal asli (Tategaki) di Typeset → Advanced dengan rotasi otomatis tanda baca vertikal.',
      'Akselerasi GPU DirectML (DirectX 12) opsional untuk LaMa, Ogkalu, dan PP-OCRv4 dengan fallback CPU.',
      'Paket proyek chapter tunggal (.yuipack) untuk mengemas semua halaman .yui dalam satu berkas.',
    ],
  },
  {
    version: '1.2.0',
    summary: 'Glosarium per seri dan Preset Export Batch',
    baru: [
      'Glosarium per seri yang otomatis disuntikkan ke Translate API dan Manual Bridge.',
      'Preset Export Batch sekali klik (Rilis Web, Arsip CBZ, Paket Lengkap, atau kustom).',
    ],
  },
  {
    version: '1.1.0',
    summary: 'Fitur harian dan keamanan sesi',
    baru: [
      'Autosave berkala dan pemulihan sesi jika aplikasi tertutup mendadak.',
      'Info ukuran cache lokal serta tombol Bersihkan cache di Pengaturan → Lanjutan.',
      'Toggle "Hanya kosong / berubah" di Translate dan indikator keyakinan OCR pada daftar balon.',
    ],
  },
  {
    version: '1.0.3',
    summary: 'Perbaikan inti hasil audit menyeluruh',
    ditingkatkan: [
      'Drag-drop ke strip halaman menambah halaman chapter dan terkunci saat sibuk atau modal terbuka.',
      'Pembersihan otomatis cache impor lama saat aplikasi mulai.',
    ],
    diperbaiki: [
      'Penyelarasan hasil Detect 1 halaman dan Auto-Clean, dukungan stem ganda .yui, dan penyaringan tag OCR kosong di Manual Bridge.',
    ],
  },
  {
    version: '1.0.2',
    summary: 'Perbaikan deteksi dan balon Shima',
    diperbaiki: [
      'Balon kecil tertutup kembali terdeteksi dan pelindung ray-cast 4 arah mencegah kotak menembus dinding balon.',
    ],
  },
  {
    version: '1.0.1',
    summary: 'Persistensi .yui chapter dan riwayat Beranda',
    baru: [
      'Pemulihan otomatis berkas .yui saat membuka folder chapter dan Save (Ctrl+S) seluruh halaman sekaligus.',
      'Dialog file native Windows dan drag-drop menjaga path asli di Rak Studio.',
    ],
  },
];

export function formatCacheBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 KB';
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

export function truncatePathMiddle(path: string, maxChars = 34): string {
  const clean = (path || '').trim();
  if (clean.length <= maxChars) return clean;
  const keepStart = Math.max(8, Math.floor((maxChars - 3) * 0.45));
  const keepEnd = Math.max(10, maxChars - 3 - keepStart);
  return `${clean.slice(0, keepStart)}...${clean.slice(clean.length - keepEnd)}`;
}

export function getModelLabels(modelId: string, provider: SupportedProvider): {
  speedText: string;
  costText: string;
  recommended: boolean;
} {
  const lower = modelId.toLowerCase();
  if (lower.includes('flash-lite') || lower.includes('nano')) {
    const recommended =
      (provider === 'gemini' && (lower === 'gemini-2.5-flash-lite' || lower === 'gemini-3.5-flash-lite')) ||
      (provider === 'openai' && lower === 'gpt-4.1-nano');
    return { speedText: 'Cepat', costText: 'Hemat', recommended };
  }
  if (lower.includes('flash') || lower.includes('mini') || lower === 'deepseek-chat') {
    const recommended =
      (provider === 'openai' && lower === 'gpt-4o-mini') ||
      (provider === 'deepseek' && lower === 'deepseek-chat');
    return { speedText: 'Cepat', costText: 'Sedang', recommended };
  }
  if (lower.includes('pro') || lower.includes('reasoner') || lower === 'gpt-4o' || lower === 'gpt-4.1') {
    return { speedText: 'Standar', costText: 'Tinggi', recommended: false };
  }
  return { speedText: 'Sedang', costText: 'Sedang', recommended: false };
}

export interface SharedDeviceStatus {
  gpuDetected: boolean;
  gpuTitle: string;
  gpuDetail: string;
  directmlTitle: string;
  directmlDetail: string;
  installedModelCount: number;
  totalModelCount: number;
  aiLocalSummary: string;
}

/* ==========================================================================
   TAB 1: TERJEMAHAN
   ========================================================================== */

export function TranslationTab({
  activeProvider,
  onProviderChange,
  apiKeyInput,
  showingSavedMask,
  showKey,
  onToggleShowKey,
  configInfo,
  hasKeyAvailable,
  effectiveApiKeyStatus,
  keyInputRef,
  needsAutoFocusKey,
  saving,
  onKeyFocus,
  onKeyBlur,
  onKeyChange,
  onRunTest,
  onCopyKey,
  onReplaceKey,
  onClearKey,
  selectModelIds,
  cleanSelectedModel,
  onModelChange,
  langPair,
  onLangPairChange,
  builtinPresets,
  activePresetId,
  onPresetChange,
  onOpenPromptEditor,
  sampleInput,
  onSampleInputChange,
  sampleOutput,
  sampleLoading,
  sampleError,
  onRunSample,
}: {
  activeProvider: SupportedProvider;
  onProviderChange: (next: SupportedProvider) => void;
  apiKeyInput: string;
  showingSavedMask: boolean;
  showKey: boolean;
  onToggleShowKey: () => void;
  configInfo: TranslationSettings | null;
  hasKeyAvailable: boolean;
  effectiveApiKeyStatus: ApiKeyStatus;
  keyInputRef: RefObject<HTMLInputElement | null>;
  needsAutoFocusKey: boolean;
  saving: boolean;
  onKeyFocus: () => void;
  onKeyBlur: () => void;
  onKeyChange: (val: string) => void;
  onRunTest: () => void;
  onCopyKey: () => void;
  onReplaceKey: () => void;
  onClearKey: () => void;
  selectModelIds: string[];
  cleanSelectedModel: string;
  onModelChange: (nextModel: string) => void;
  langPair: string;
  onLangPairChange: (next: string) => void;
  builtinPresets: StylePreset[];
  activePresetId: string;
  onPresetChange: (nextId: string) => void;
  onOpenPromptEditor: () => void;
  sampleInput: string;
  onSampleInputChange: (val: string) => void;
  sampleOutput: string | null;
  sampleLoading: boolean;
  sampleError: string | null;
  onRunSample: () => void;
}) {
  const [keyMenuOpen, setKeyMenuOpen] = useState(false);
  const keyMenuBtnRef = useRef<HTMLButtonElement>(null);

  const modelOptions = useMemo<SelectOption<string>[]>(
    () =>
      selectModelIds.map(id => {
        const info = getModelLabels(id, activeProvider);
        return {
          value: id,
          label: id,
          searchText: `${id} ${info.speedText} ${info.costText}`,
        };
      }),
    [selectModelIds, activeProvider],
  );

  const presetOptions = useMemo<SelectOption<string>[]>(
    () => [
      ...builtinPresets.map(preset => ({
        value: preset.id,
        label: preset.name,
        searchText: preset.sublabel ?? '',
      })),
      { value: 'custom', label: 'Kustom', dividerBefore: true },
    ],
    [builtinPresets],
  );

  const handleCopySampleResult = () => {
    if (!sampleOutput) return;
    void navigator.clipboard?.writeText(sampleOutput).catch(() => {});
    Toast.success('Hasil terjemahan disalin');
  };

  return (
    <>
      <SettingsSection
        title="Layanan AI"
        description="Pilih penyedia terjemahan, kelola API key, dan tentukan model yang aktif."
      >
        <SettingRow
          label="Penyedia"
          description="Layanan AI yang digunakan untuk menerjemahkan dialog komik."
        >
          <SegmentedControl
            options={PROVIDER_SEGMENTS}
            value={activeProvider}
            onChange={onProviderChange}
            ariaLabel="Penyedia layanan terjemahan"
            firstControlSection="translation"
          />
        </SettingRow>

        <SettingRow
          label="API Key"
          htmlFor="yuchi-api-key-input"
          description="Kunci autentikasi disimpan lokal di perangkat Anda dan tidak pernah dicatat ke log."
          stacked
        >
          <div className="ys-apikey-stack">
            <div className="ys-apikey-row">
              <div
                className={`ys-input-group ${effectiveApiKeyStatus.state === 'error' ? 'is-error' : ''}`.trim()}
              >
                <input
                  id="yuchi-api-key-input"
                  ref={keyInputRef}
                  data-autofocus={needsAutoFocusKey ? 'true' : undefined}
                  type={showingSavedMask || showKey ? 'text' : 'password'}
                  className="ys-input-group-field"
                  value={showingSavedMask ? (configInfo?.keyPreview || '') : apiKeyInput}
                  readOnly={showingSavedMask}
                  autoComplete="off"
                  spellCheck={false}
                  placeholder={activeProvider === 'gemini' ? 'AIzaSy...' : 'sk-...'}
                  onFocus={onKeyFocus}
                  onBlur={onKeyBlur}
                  onChange={event => onKeyChange(event.target.value)}
                />
                <button
                  type="button"
                  className="ys-input-group-btn"
                  aria-label={showKey ? 'Sembunyikan API key' : 'Tampilkan API key'}
                  title={
                    showingSavedMask
                      ? 'Key tersimpan tersamar demi keamanan; pilih Ganti key untuk mengetik ulang'
                      : showKey
                        ? 'Sembunyikan key'
                        : 'Tampilkan key'
                  }
                  disabled={showingSavedMask}
                  onClick={onToggleShowKey}
                >
                  {showKey && !showingSavedMask ? (
                    <EyeOff size={15} strokeWidth={1.7} aria-hidden="true" />
                  ) : (
                    <Eye size={15} strokeWidth={1.7} aria-hidden="true" />
                  )}
                </button>
                <button
                  ref={keyMenuBtnRef}
                  type="button"
                  className="ys-input-group-btn"
                  aria-label="Menu aksi API key"
                  aria-haspopup="menu"
                  aria-expanded={keyMenuOpen}
                  onClick={() => setKeyMenuOpen(prev => !prev)}
                >
                  <MoreHorizontal size={16} strokeWidth={1.75} aria-hidden="true" />
                </button>
              </div>

              <Button
                variant="secondary"
                loading={effectiveApiKeyStatus.state === 'testing'}
                disabled={!hasKeyAvailable}
                onClick={onRunTest}
              >
                Test koneksi
              </Button>
            </div>

            <MenuPopover
              open={keyMenuOpen}
              anchorEl={keyMenuBtnRef.current}
              onClose={restore => {
                setKeyMenuOpen(false);
                if (restore) requestAnimationFrame(() => keyMenuBtnRef.current?.focus());
              }}
              ariaLabel="Menu aksi API key"
            >
              <button
                type="button"
                role="menuitem"
                className="ys-popover-option"
                disabled={!hasKeyAvailable}
                onClick={() => {
                  setKeyMenuOpen(false);
                  onCopyKey();
                }}
              >
                <span className="ys-inline-control-pair">
                  <Copy size={14} strokeWidth={1.65} aria-hidden="true" />
                  <span>Salin key</span>
                </span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="ys-popover-option"
                onClick={() => {
                  setKeyMenuOpen(false);
                  onReplaceKey();
                }}
              >
                <span className="ys-inline-control-pair">
                  <RefreshCw size={14} strokeWidth={1.65} aria-hidden="true" />
                  <span>Ganti key</span>
                </span>
              </button>
              <div className="ys-popover-divider" />
              <button
                type="button"
                role="menuitem"
                className="ys-popover-option is-danger"
                disabled={!hasKeyAvailable || saving}
                onClick={() => {
                  setKeyMenuOpen(false);
                  onClearKey();
                }}
              >
                <span className="ys-inline-control-pair">
                  <Trash2 size={14} strokeWidth={1.65} aria-hidden="true" />
                  <span>Hapus key</span>
                </span>
              </button>
            </MenuPopover>

            <div className="ys-apikey-meta">
              {effectiveApiKeyStatus.state === 'connected' && (
                <StatusBadge tone="ok">
                  {effectiveApiKeyStatus.latencyMs > 0 ? (
                    <>
                      Terhubung · <span className="ys-mono">{effectiveApiKeyStatus.latencyMs} ms</span>
                    </>
                  ) : (
                    'Terhubung'
                  )}
                </StatusBadge>
              )}
              {effectiveApiKeyStatus.state === 'testing' && (
                <StatusBadge tone="loading">Menguji koneksi...</StatusBadge>
              )}
              {effectiveApiKeyStatus.state === 'error' && (
                <StatusBadge tone="error">Gagal · {effectiveApiKeyStatus.reason}</StatusBadge>
              )}
              {(effectiveApiKeyStatus.state === 'untested' || effectiveApiKeyStatus.state === 'empty') && (
                <StatusBadge tone="neutral">Belum diuji</StatusBadge>
              )}

              <a
                href={PROVIDER_KEY_URLS[activeProvider]}
                target="_blank"
                rel="noreferrer"
                className="ys-link"
                onClick={event => {
                  event.preventDefault();
                  void openExternalUrl(PROVIDER_KEY_URLS[activeProvider]);
                }}
              >
                <span>Dapatkan key</span>
                <ExternalLink size={12} strokeWidth={1.7} aria-hidden="true" />
              </a>
            </div>
          </div>
        </SettingRow>

        <SettingRow
          label="Model"
          description="Menentukan kecepatan respons dan biaya token setiap halaman."
          stacked
        >
          <Select
            options={modelOptions}
            value={cleanSelectedModel}
            onChange={onModelChange}
            ariaLabel="Pilih model terjemahan"
            fullWidth
            renderValue={opt => {
              const id = opt?.value ?? cleanSelectedModel;
              const info = getModelLabels(id, activeProvider);
              return (
                <span className="ys-model-trigger-inner">
                  <span className="ys-model-opt-top">
                    <span className="ys-model-opt-id">{id}</span>
                    {info.recommended && (
                      <StatusBadge tone="accent" icon={null}>
                        Disarankan
                      </StatusBadge>
                    )}
                  </span>
                  <span className="ys-model-trigger-meta">
                    Kecepatan: {info.speedText} · Biaya: {info.costText}
                  </span>
                </span>
              );
            }}
            renderOption={opt => {
              const info = getModelLabels(opt.value, activeProvider);
              return (
                <div className="ys-model-opt-content">
                  <div className="ys-model-opt-top">
                    <span className="ys-model-opt-id">{opt.value}</span>
                    {info.recommended && (
                      <StatusBadge tone="accent" icon={null}>
                        Disarankan
                      </StatusBadge>
                    )}
                  </div>
                  <span className="ys-model-opt-meta">
                    Kecepatan: {info.speedText} · Biaya: {info.costText}
                  </span>
                </div>
              );
            }}
          />
        </SettingRow>
      </SettingsSection>

      <SettingsSection
        title="Gaya terjemahan"
        description="Sesuaikan bahasa tujuan dan instruksi gaya dialog komik."
      >
        <SettingRow
          label="Bahasa target"
          description="Bahasa hasil terjemahan untuk seluruh balon bicara."
        >
          <Select
            options={TARGET_LANGUAGE_OPTIONS}
            value={langPair}
            onChange={onLangPairChange}
            ariaLabel="Pilih bahasa target"
            searchable
            searchPlaceholder="Cari bahasa..."
            minPopoverWidth={220}
          />
        </SettingRow>

        <SettingRow
          label="Gaya bahasa"
          description="Atur nada percakapan atau ubah instruksi prompt secara langsung."
        >
          <div className="ys-inline-control-pair">
            <Select
              options={presetOptions}
              value={activePresetId}
              onChange={onPresetChange}
              ariaLabel="Pilih gaya bahasa terjemahan"
              minPopoverWidth={240}
            />
            <Button variant="secondary" onClick={onOpenPromptEditor}>
              <Pencil size={14} strokeWidth={1.7} aria-hidden="true" />
              <span>Kustomisasi</span>
            </Button>
          </div>
        </SettingRow>
      </SettingsSection>

      <SettingsSection
        title="Coba terjemahan"
        description="Uji penyedia, model, dan gaya bahasa aktif pada satu baris dialog."
      >
        <div className="ys-try-grid">
          <div className="ys-try-pane">
            <div className="ys-try-pane-head">
              <label htmlFor="ys-sample-source" className="ys-try-pane-label">
                Teks asli
              </label>
              <Button
                variant="secondary"
                loading={sampleLoading}
                disabled={!sampleInput.trim()}
                onClick={onRunSample}
              >
                Terjemahkan
              </Button>
            </div>
            <textarea
              id="ys-sample-source"
              className="ys-try-textarea"
              value={sampleInput}
              placeholder="Masukkan teks asli komik untuk diuji..."
              onChange={event => onSampleInputChange(event.target.value)}
            />
          </div>

          <div className="ys-try-pane">
            <div className="ys-try-pane-head">
              <span className="ys-try-pane-label">Hasil</span>
              <Button
                variant="ghost"
                disabled={!sampleOutput || sampleLoading}
                aria-label="Salin hasil terjemahan"
                onClick={handleCopySampleResult}
              >
                <Copy size={14} strokeWidth={1.7} aria-hidden="true" />
                <span>Salin</span>
              </Button>
            </div>
            <div className="ys-try-result-body" aria-live="polite">
              {sampleLoading ? (
                <span className="ys-try-loading">
                  <Loader2 size={14} strokeWidth={1.8} className="ys-spin" aria-hidden="true" />
                  <span>Menerjemahkan kalimat...</span>
                </span>
              ) : sampleError ? (
                <StatusBadge tone="error">Gagal · {sampleError}</StatusBadge>
              ) : sampleOutput ? (
                <span>{sampleOutput}</span>
              ) : (
                <span className="ys-try-empty">
                  Tekan Terjemahkan untuk melihat hasil berdasarkan konfigurasi aktif.
                </span>
              )}
            </div>
          </div>
        </div>
      </SettingsSection>
    </>
  );
}

/* ==========================================================================
   TAB 2: ENGINE & AI
   ========================================================================== */

export function EngineTab({
  deviceStatus,
  detectionModel,
  onDetectionModelChange,
  inpaintingEngine,
  onInpaintingEngineChange,
  executionProvider,
  enginePrefsBusy,
  hasApi,
  onExecutionProviderChange,
  isModelInstalled,
  downloadingModelId,
  downloadProgress,
  onDownloadModel,
}: {
  deviceStatus: SharedDeviceStatus;
  detectionModel: 'majime_v2' | 'majime_v1' | 'shimeji_v1' | 'ogkalu' | 'yolo_shima';
  onDetectionModelChange: (next: 'majime_v2' | 'shimeji_v1' | 'ogkalu') => void;
  inpaintingEngine: 'lama' | 'opencv';
  onInpaintingEngineChange: (next: 'lama' | 'opencv') => void;
  executionProvider: 'auto' | 'cpu';
  enginePrefsBusy: boolean;
  hasApi: boolean;
  onExecutionProviderChange: (next: 'auto' | 'cpu') => void;
  isModelInstalled: (spec: ManageableModelSpec) => boolean;
  downloadingModelId: string | null;
  downloadProgress: number;
  onDownloadModel: (spec: ManageableModelSpec) => void;
}) {
  const detectionOptions: SelectOption<'majime_v2' | 'shimeji_v1' | 'ogkalu'>[] = DETECTION_ENGINES.map(e => ({
    value: e.id,
    label: e.label,
  }));

  const inpaintingOptions: SelectOption<'lama' | 'opencv'>[] = INPAINTING_ENGINES.map(e => ({
    value: e.id,
    label: e.label,
  }));

  const normalizedDet: 'majime_v2' | 'shimeji_v1' | 'ogkalu' =
    detectionModel === 'shimeji_v1' || detectionModel === 'ogkalu' ? detectionModel : 'majime_v2';

  return (
    <>
      <SettingsSection
        title="Status perangkat"
        description="Informasi akselerasi perangkat keras dan model AI lokal yang siap digunakan."
      >
        <div className="ys-device-grid">
          <div className="ys-device-stat">
            <span className="ys-device-stat-label">GPU</span>
            <span className="ys-device-stat-value" title={deviceStatus.gpuTitle}>
              {deviceStatus.gpuTitle}
            </span>
            <span className="ys-device-stat-sub ys-mono">{deviceStatus.gpuDetail}</span>
          </div>
          <div className="ys-device-stat">
            <span className="ys-device-stat-label">DirectML</span>
            <span className="ys-device-stat-value" title={deviceStatus.directmlTitle}>
              {deviceStatus.directmlTitle}
            </span>
            <span className="ys-device-stat-sub">{deviceStatus.directmlDetail}</span>
          </div>
          <div className="ys-device-stat">
            <span className="ys-device-stat-label">Model terpasang</span>
            <span className="ys-device-stat-value ys-mono">
              {deviceStatus.installedModelCount} / {deviceStatus.totalModelCount}
            </span>
            <span className="ys-device-stat-sub">Model lokal aktif</span>
          </div>
        </div>
      </SettingsSection>

      <SettingsSection
        title="Model"
        description="Pilih model bawaan untuk deteksi balon bicara dan penghapusan teks."
      >
        <SettingRow
          label="Model deteksi"
          description="Mendeteksi balon bicara, teks bebas, dan kotak dialog pada halaman."
        >
          <div className="ys-inline-control-pair">
            <Select
              options={detectionOptions}
              value={normalizedDet}
              onChange={onDetectionModelChange}
              ariaLabel="Pilih model deteksi"
              firstControlSection="engine"
              minPopoverWidth={220}
            />
            <StatusBadge tone="ok">Terpasang</StatusBadge>
          </div>
        </SettingRow>

        <SettingRow
          label="Mode inpainting"
          description="Menghapus teks asli dan memulihkan tekstur latar belakang gambar."
        >
          <div className="ys-inline-control-pair">
            <Select
              options={inpaintingOptions}
              value={inpaintingEngine}
              onChange={onInpaintingEngineChange}
              ariaLabel="Pilih mode inpainting"
              minPopoverWidth={220}
            />
            <StatusBadge tone="ok">Terpasang</StatusBadge>
          </div>
        </SettingRow>
      </SettingsSection>

      <SettingsSection
        title="Akselerasi"
        description="Atur perangkat komputasi yang menjalankan inferensi ONNX lokal."
      >
        <SettingRow
          label="Mode eksekusi ONNX"
          description="Otomatis (GPU) mempercepat deteksi dan inpainting lewat DirectML; CPU saja menghemat VRAM tetapi berjalan lebih lambat."
        >
          <SegmentedControl
            options={[
              { value: 'auto', label: 'Otomatis (GPU)' },
              { value: 'cpu', label: 'CPU saja' },
            ]}
            value={executionProvider}
            onChange={onExecutionProviderChange}
            disabled={enginePrefsBusy || !hasApi}
            ariaLabel="Mode akselerasi ONNX"
          />
        </SettingRow>
      </SettingsSection>

      <SettingsSection
        title="Kelola model"
        description="Daftar model AI lokal untuk deteksi, OCR, dan inpainting."
      >
        <div className="ys-model-list" role="list" aria-label="Daftar model AI lokal">
          {MANAGEABLE_MODELS.map(spec => {
            const installed = isModelInstalled(spec);
            const isDownloading = downloadingModelId === spec.id;
            const needsGpu = !installed && spec.requiresGpu && !deviceStatus.gpuDetected;
            return (
              <div key={spec.id} className="ys-model-list-row" role="listitem">
                <div className="ys-model-list-info">
                  <span className="ys-model-list-name">{spec.name}</span>
                  <span className="ys-model-list-role">
                    {spec.category} · {spec.role}
                  </span>
                  {isDownloading && (
                    <div className="ys-dl-bar" aria-label={`Mengunduh ${spec.name} ${downloadProgress}%`}>
                      <div
                        className="ys-dl-bar-fill"
                        style={{ width: `${Math.min(100, Math.max(0, downloadProgress))}%` }}
                      />
                    </div>
                  )}
                </div>
                <div className="ys-model-list-right">
                  <span className="ys-model-size">{spec.sizeLabel}</span>
                  {isDownloading ? (
                    <StatusBadge tone="loading" mono>
                      {downloadProgress}%
                    </StatusBadge>
                  ) : installed ? (
                    <StatusBadge tone="ok">Terpasang</StatusBadge>
                  ) : needsGpu ? (
                    <StatusBadge tone="warn">Perlu GPU</StatusBadge>
                  ) : (
                    <Button
                      variant="secondary"
                      disabled={Boolean(downloadingModelId)}
                      onClick={() => onDownloadModel(spec)}
                    >
                      <Download size={14} strokeWidth={1.7} aria-hidden="true" />
                      <span>Unduh</span>
                    </Button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </SettingsSection>
    </>
  );
}

/* ==========================================================================
   TAB 3: FONT KOMIK
   ========================================================================== */

export function FontsTab({
  defaultFont,
  availableFonts,
  presetSlot,
  presetFontsMap,
  fontFileInputRef,
  onDefaultFontChange,
  onPresetSlotChange,
  onAddFontFiles,
}: {
  defaultFont: string;
  availableFonts: string[];
  presetSlot: 1 | 2 | 3 | 4 | 5;
  presetFontsMap: Record<1 | 2 | 3 | 4 | 5, string>;
  fontFileInputRef: RefObject<HTMLInputElement | null>;
  onDefaultFontChange: (nextFont: string) => void;
  onPresetSlotChange: (slot: 1 | 2 | 3 | 4 | 5) => void;
  onAddFontFiles: (files: FileList | null) => void;
}) {
  const [previewText, setPreviewText] = useState(FONT_PREVIEW_ID_DEFAULT);

  const fontOptions = useMemo<SelectOption<string>[]>(
    () => availableFonts.map(f => ({ value: f, label: f })),
    [availableFonts],
  );

  return (
    <>
      <SettingsSection
        title="Font utama"
        description="Pilih font bawaan untuk balon baru dan uji tampilannya secara langsung."
        headerAction={
          <>
            <span className="ys-mono" style={{ fontSize: 'var(--ys-fs-help)', color: 'var(--ys-text-secondary)' }}>
              {availableFonts.length} font terpasang
            </span>
            <input
              ref={fontFileInputRef}
              type="file"
              accept=".ttf,.otf"
              multiple
              className="ys-sr-only"
              aria-label="Unggah berkas font .ttf atau .otf"
              onChange={event => onAddFontFiles(event.target.files)}
            />
            <Button variant="secondary" onClick={() => fontFileInputRef.current?.click()}>
              <Upload size={14} strokeWidth={1.7} aria-hidden="true" />
              <span>Tambah font</span>
            </Button>
          </>
        }
      >
        <div className="ys-font-workbench">
          <div className="ys-font-controls-col">
            <div className="ys-field-block">
              <label htmlFor="yuchi-default-font-trigger" className="ys-setting-label">
                Font default
              </label>
              <Select
                id="yuchi-default-font-trigger"
                options={fontOptions}
                value={defaultFont}
                onChange={onDefaultFontChange}
                ariaLabel="Pilih font default"
                searchable
                searchPlaceholder="Cari nama font..."
                fullWidth
                firstControlSection="fonts"
                renderValue={opt => {
                  const name = opt?.label ?? defaultFont;
                  return <span style={{ fontFamily: `"${name}", var(--ys-font-sans)` }}>{name}</span>;
                }}
                renderOption={opt => (
                  <span style={{ fontFamily: `"${opt.label}", var(--ys-font-sans)` }}>{opt.label}</span>
                )}
              />
            </div>

            <div className="ys-field-block">
              <label htmlFor="ys-font-preview-input" className="ys-setting-label">
                Teks pratinjau
              </label>
              <input
                id="ys-font-preview-input"
                type="text"
                className="ys-text-input"
                value={previewText}
                placeholder="Ketik dialog komik..."
                onChange={event => setPreviewText(event.target.value)}
              />
              <span className="ys-setting-desc">
                Ketik contoh dialog untuk melihat keterbacaan di dalam balon bicara.
              </span>
            </div>
          </div>

          <div className="ys-font-preview-col" aria-label="Pratinjau balon bicara">
            <div className="ys-speech-bubble-wrap">
              <div
                className="ys-speech-bubble"
                style={{ fontFamily: `"${defaultFont}", var(--ys-font-sans)` }}
              >
                {previewText.trim() || FONT_PREVIEW_ID_DEFAULT}
              </div>
              <svg
                width="26"
                height="16"
                viewBox="0 0 26 16"
                fill="none"
                className="ys-speech-bubble-tail"
                aria-hidden="true"
              >
                <path
                  d="M6 0 L12 14 L20 0"
                  fill="var(--ys-bubble-bg)"
                  stroke="var(--ys-bubble-stroke)"
                  strokeWidth="2"
                  strokeLinejoin="round"
                />
                <path d="M5 0 H21" stroke="var(--ys-bubble-bg)" strokeWidth="3" />
              </svg>
            </div>
            <p className="ys-font-jp-ref" title={FONT_PREVIEW_JP}>
              Pembanding asli: {FONT_PREVIEW_JP}
            </p>
          </div>
        </div>
      </SettingsSection>

      <SettingsSection
        title="Preset tipografi"
        description="Pilih slot preset 1 hingga 5 untuk penggantian font cepat di panel tipografi."
      >
        <div className="ys-preset-grid" role="radiogroup" aria-label="Preset tipografi 1 sampai 5">
          {([1, 2, 3, 4, 5] as const).map(slot => {
            const active = presetSlot === slot;
            const fontName = presetFontsMap[slot] ?? defaultFont;
            return (
              <button
                key={slot}
                type="button"
                role="radio"
                aria-checked={active}
                className={`ys-preset-card ${active ? 'is-active' : ''}`.trim()}
                onClick={() => onPresetSlotChange(slot)}
              >
                <div className="ys-preset-card-top">
                  <span className="ys-preset-num">{slot}</span>
                </div>
                <span
                  className="ys-preset-sample"
                  style={{ fontFamily: `"${fontName}", var(--ys-font-sans)` }}
                  aria-hidden="true"
                >
                  Aa
                </span>
                <span className="ys-preset-name" title={fontName}>
                  {fontName}
                </span>
              </button>
            );
          })}
        </div>
      </SettingsSection>
    </>
  );
}

/* ==========================================================================
   TAB 4: UMUM & EKSPOR
   ========================================================================== */

export function GeneralExportTab({
  appearance,
  onExportFormatChange,
  onPickFolder,
  onUiLanguageChange,
  onAutoSaveChange,
}: {
  appearance: AtelierSettings['appearance'];
  onExportFormatChange: (fmt: 'cbz' | 'psd' | 'png') => void;
  onPickFolder: () => void;
  onUiLanguageChange: (lang: 'id' | 'en' | 'ja') => void;
  onAutoSaveChange: (sec: 0 | 90 | 180 | 300 | 600 | 900 | 1800) => void;
}) {
  const autoSaveOptions = useMemo<SelectOption<string>[]>(
    () => AUTO_SAVE_INTERVAL_OPTIONS.map(opt => ({ value: String(opt.value), label: opt.label })),
    [],
  );
  const activeAutoSave = String(appearance.autoSaveIntervalSec ?? 180);

  return (
    <>
      <SettingsSection
        title="Ekspor"
        description="Atur format keluaran utama dan lokasi penyimpanan hasil ekspor."
      >
        <SettingRow
          label="Format ekspor default"
          description={EXPORT_FORMAT_DESCRIPTIONS[appearance.defaultExportFormat]}
        >
          <SegmentedControl
            options={[
              { value: 'cbz', label: 'CBZ' },
              { value: 'psd', label: 'PSD' },
              { value: 'png', label: 'PNG' },
            ]}
            value={appearance.defaultExportFormat}
            onChange={onExportFormatChange}
            ariaLabel="Format ekspor default"
            firstControlSection="display"
          />
        </SettingRow>

        <SettingRow
          label="Folder tujuan"
          description="Folder bawaan tempat berkas hasil ekspor disimpan."
        >
          <div className="ys-folder-box">
            <span className="ys-path-chip" title={appearance.exportFolder}>
              {truncatePathMiddle(appearance.exportFolder, 32)}
            </span>
            <Button variant="secondary" onClick={onPickFolder}>
              Ubah
            </Button>
          </div>
        </SettingRow>
      </SettingsSection>

      <SettingsSection
        title="Aplikasi"
        description="Pengaturan bahasa antarmuka dan penyimpanan otomatis proyek."
      >
        <SettingRow
          label="Bahasa antarmuka"
          description="Bahasa yang digunakan pada menu dan dialog aplikasi."
        >
          <Select
            options={UI_LANGUAGE_OPTIONS}
            value={appearance.uiLanguage}
            onChange={onUiLanguageChange}
            ariaLabel="Pilih bahasa antarmuka"
          />
        </SettingRow>

        <SettingRow
          label="Simpan otomatis proyek (.yui)"
          description="Menyimpan progres proyek secara berkala untuk mencegah kehilangan pekerjaan."
        >
          <Select
            options={autoSaveOptions}
            value={activeAutoSave}
            onChange={val => {
              const num = Number(val) as 0 | 90 | 180 | 300 | 600 | 900 | 1800;
              onAutoSaveChange(num);
            }}
            ariaLabel="Pilih interval simpan otomatis proyek"
          />
        </SettingRow>
      </SettingsSection>
    </>
  );
}

/* ==========================================================================
   TAB 5: LANJUTAN
   ========================================================================== */

export function AdvancedTab({
  autoFitDefault,
  onAutoFitChange,
  onOpenShortcuts,
  cacheInfo,
  cacheBusy,
  hasApi,
  onRequestClearCache,
}: {
  autoFitDefault: boolean;
  onAutoFitChange: (next: boolean) => void;
  onOpenShortcuts: () => void;
  cacheInfo: SystemCacheInfo | null;
  cacheBusy: boolean;
  hasApi: boolean;
  onRequestClearCache: () => void;
}) {
  const totalBytes = cacheInfo?.totalBytes ?? 0;
  const cacheEmpty = !cacheInfo || totalBytes <= 0;

  return (
    <>
      <SettingsSection
        title="Editor"
        description="Pengaturan bantuan penataan teks dan pintasan keyboard kanvas."
      >
        <SettingRow
          label="Auto-Fit default"
          description="Sesuaikan ukuran teks otomatis agar pas di balon"
        >
          <Switch
            checked={autoFitDefault}
            onChange={onAutoFitChange}
            ariaLabel="Aktifkan Auto-Fit default"
            firstControlSection="advanced"
          />
        </SettingRow>

        <SettingRow
          label="Pintasan keyboard"
          description="Sesuaikan kombinasi tombol cepat untuk alat studio dan navigasi."
        >
          <Button variant="secondary" onClick={onOpenShortcuts}>
            Atur
          </Button>
        </SettingRow>
      </SettingsSection>

      <SettingsSection
        title="Penyimpanan"
        description="Kelola berkas cache sementara yang disimpan oleh YuchiVers."
      >
        <SettingRow
          label="Cache lokal"
          description="Berkas impor sementara dan salinan pemulihan sesi. Proyek .yui Anda tidak terpengaruh."
        >
          <div className="ys-inline-control-pair">
            <span className="ys-mono" style={{ fontSize: 'var(--ys-fs-help)', color: 'var(--ys-text-secondary)' }}>
              {cacheInfo ? formatCacheBytes(totalBytes) : '—'}
            </span>
            <Button
              variant="secondary"
              loading={cacheBusy}
              disabled={!hasApi || cacheEmpty}
              onClick={onRequestClearCache}
            >
              <Trash2 size={14} strokeWidth={1.7} aria-hidden="true" />
              <span>Bersihkan cache</span>
            </Button>
          </div>
        </SettingRow>
      </SettingsSection>
    </>
  );
}

/* ==========================================================================
   TAB 6: TENTANG
   ========================================================================== */

export function AboutTab({
  appVersion,
  deviceStatus,
  activeDetectionLabel,
}: {
  appVersion: string;
  deviceStatus: SharedDeviceStatus;
  activeDetectionLabel: string;
}) {
  const [openVersions, setOpenVersions] = useState<Record<string, boolean>>(() => ({
    [APP_CHANGELOG_GROUPED[0].version]: true,
  }));

  const toggleVersion = (ver: string) => {
    setOpenVersions(prev => ({ ...prev, [ver]: !prev[ver] }));
  };

  return (
    <>
      <div className="ys-about-hero">
        <MangaCleanLogo size={42} />
        <div className="ys-about-hero-copy">
          <div className="ys-about-hero-row">
            <h4 className="ys-about-app-name">YuchiVers</h4>
            <StatusBadge tone="neutral" mono icon={null}>
              v{appVersion}
            </StatusBadge>
          </div>
          <p className="ys-about-author">by Bagas · YuchiVers Labs</p>
        </div>
      </div>

      <div className="ys-about-grid">
        <div className="ys-about-info-card">
          <span className="ys-about-info-label">Runtime</span>
          <span className="ys-about-info-val">Rust + Tauri v2</span>
          <span className="ys-about-info-sub">Aplikasi desktop native</span>
        </div>
        <div className="ys-about-info-card">
          <span className="ys-about-info-label">AI Lokal</span>
          <span className="ys-about-info-val" title={deviceStatus.aiLocalSummary}>
            {deviceStatus.aiLocalSummary}
          </span>
          <span className="ys-about-info-sub" title={deviceStatus.gpuTitle}>
            {deviceStatus.gpuTitle}
          </span>
        </div>
        <div className="ys-about-info-card">
          <span className="ys-about-info-label">Detektor</span>
          <span className="ys-about-info-val">MajimeV2 / ShimejiV1</span>
          <span className="ys-about-info-sub">Aktif: {activeDetectionLabel}</span>
        </div>
      </div>

      <SettingsSection
        title="Riwayat perubahan"
        description="Catatan pembaruan resmi per versi YuchiVers."
      >
        <div className="ys-changelog-list">
          {APP_CHANGELOG_GROUPED.map((rel, idx) => {
            const isOpen = Boolean(openVersions[rel.version]);
            const bodyId = `ys-changelog-body-${rel.version}`;
            return (
              <div key={rel.version} className={`ys-accordion-item ${isOpen ? 'is-open' : ''}`.trim()}>
                <button
                  type="button"
                  data-section-first-control={idx === 0 ? 'about' : undefined}
                  className="ys-accordion-trigger"
                  aria-expanded={isOpen}
                  aria-controls={bodyId}
                  onClick={() => toggleVersion(rel.version)}
                >
                  <span className="ys-accordion-trigger-left">
                    <span className="ys-accordion-ver">v{rel.version}</span>
                    {idx === 0 && (
                      <StatusBadge tone="accent" icon={null}>
                        Terbaru
                      </StatusBadge>
                    )}
                    <span className="ys-accordion-summary">{rel.summary}</span>
                  </span>
                  <ChevronDown
                    size={16}
                    strokeWidth={1.75}
                    className={`ys-chevron ${isOpen ? 'is-open' : ''}`.trim()}
                    aria-hidden="true"
                  />
                </button>

                {isOpen && (
                  <div id={bodyId} className="ys-accordion-body">
                    {rel.baru && rel.baru.length > 0 && (
                      <div className="ys-changelog-group">
                        <span className="ys-changelog-group-title is-new">Baru</span>
                        <ul className="ys-changelog-bullets">
                          {rel.baru.map(item => (
                            <li key={item}>{item}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                    {rel.ditingkatkan && rel.ditingkatkan.length > 0 && (
                      <div className="ys-changelog-group">
                        <span className="ys-changelog-group-title is-improved">Ditingkatkan</span>
                        <ul className="ys-changelog-bullets">
                          {rel.ditingkatkan.map(item => (
                            <li key={item}>{item}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                    {rel.diperbaiki && rel.diperbaiki.length > 0 && (
                      <div className="ys-changelog-group">
                        <span className="ys-changelog-group-title is-fixed">Diperbaiki</span>
                        <ul className="ys-changelog-bullets">
                          {rel.diperbaiki.map(item => (
                            <li key={item}>{item}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </SettingsSection>
    </>
  );
}
