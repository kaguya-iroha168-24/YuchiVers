export interface StylePreset {
  id: string;
  name: string;
  sublabel?: string;
  prompt: string;
  builtin?: boolean;
}

export interface ShortcutDefinition {
  id: string;
  label: string;
  description: string;
  defaultKey: string;
}

export const DEFAULT_SHORTCUT_ITEMS: ReadonlyArray<ShortcutDefinition> = [
  { id: 'auto-clean', label: 'Auto-Clean halaman', description: 'Deteksi bubble & bersihkan halaman aktif', defaultKey: 'D' },
  { id: 'translate-chapter', label: 'Terjemahkan chapter', description: 'Jalankan terjemahan seluruh halaman chapter', defaultKey: 'Ctrl+Shift+T' },
  { id: 'approve-next', label: 'Setujui & lanjut', description: 'Setujui terjemahan bubble lalu ke bubble berikut', defaultKey: 'Ctrl+Enter' },
  { id: 'heal-brush', label: 'Spot brush / Inpaint', description: 'Hapus teks atau noda dengan kuas inpainting', defaultKey: 'B' },
  { id: 'touchup-brush', label: 'Bubble touch-up', description: 'Hapus sisa huruf aman di dalam garis bubble', defaultKey: 'W' },
  { id: 'manual-rect', label: 'Kotak manual', description: 'Gambar area deteksi atau inpaint manual', defaultKey: 'L' },
  { id: 'select', label: 'Alat pilih', description: 'Pilih, geser, atau ubah ukuran box bubble', defaultKey: 'V' },
  { id: 'eraser', label: 'Penghapus mask', description: 'Kurangi bagian mask yang tidak diperlukan', defaultKey: 'E' },
  { id: 'text', label: 'Alat tipografi', description: 'Tambah atau edit teks terjemahan di kanvas', defaultKey: 'T' },
  { id: 'cycle-view', label: 'Ganti mode kanvas', description: 'Beralih antara tampilan Split, Curtain, dan Focus', defaultKey: '\\' },
  { id: 'peek-raw', label: 'Intip gambar asli', description: 'Tahan untuk melihat halaman asli tanpa overlay', defaultKey: 'Space' },
  { id: 'command-palette', label: 'Palet perintah', description: 'Cari aksi dan navigasi cepat studio', defaultKey: 'Ctrl+K' },
  { id: 'export', label: 'Ekspor hasil', description: 'Buka jendela ekspor halaman atau arsip', defaultKey: 'Ctrl+E' },
  { id: 'settings', label: 'Pengaturan', description: 'Buka jendela Pengaturan Yuchi', defaultKey: 'Ctrl+,' },
  { id: 'undo', label: 'Urungkan', description: 'Batalkan perubahan terakhir di kanvas', defaultKey: 'Ctrl+Z' },
  { id: 'redo', label: 'Ulangi', description: 'Terapkan kembali perubahan yang dibatalkan', defaultKey: 'Ctrl+Shift+Z' },
];

export const DEFAULT_SHORTCUT_BINDINGS: Record<string, string> = Object.fromEntries(
  DEFAULT_SHORTCUT_ITEMS.map(item => [item.id, item.defaultKey]),
);

export function estimatePromptTokens(text: string): number {
  const trimmed = text.trim();
  if (!trimmed) return 0;
  // Lightweight CJK + Latin token heuristic (~1 token per 4 Latin chars, ~1 token per 1.5 CJK chars)
  let units = 0;
  for (const ch of trimmed) {
    units += ch.charCodeAt(0) > 0x2e7f ? 0.68 : 0.26;
  }
  return Math.max(1, Math.round(units));
}

export interface AtelierSettings {
  translate: {
    langPair: string;
    translationMode: 'per_page' | 'per_bubble' | 'glossary_locked';
    providerName: 'gemini' | 'openai' | 'deepseek' | 'ollama';
    model: string;
    modelStrategy: 'cheapest' | 'balanced' | 'manual';
    autoPickCheapest: boolean;
    rememberKey: boolean;
    activePresetId: string;
    customPrompt: string;
    presets: StylePreset[];
  };
  bubbleOcr: {
    detectionModel: 'majime_v2' | 'majime_v1' | 'shimeji_v1' | 'ogkalu' | 'yolo_shima';
    yoloConfidence: number;
    boxPadding: number;
    autoMergeOverlapping: boolean;
    ocrEngine: 'ogkalu' | 'mangaocr';
  };
  inpainting: {
    defaultEngine: 'lama' | 'opencv';
    autoDilation: number;
    autoWhiteHalo?: boolean;
    vramPolicy: 'keep_in_vram' | 'sequential_low_vram';
  };
  appearance: {
    theme: 'sumi-dark';
    defaultExportFormat: 'cbz' | 'psd' | 'png';
    exportFolder: string;
    uiLanguage: 'id' | 'en' | 'ja';
    autoSaveIntervalSec?: 0 | 90 | 180 | 300 | 600 | 900 | 1800;
  };
  typography: {
    defaultFont: string;
    defaultPresetSlot: 1 | 2 | 3 | 4 | 5;
    presetFonts?: Record<1 | 2 | 3 | 4 | 5, string>;
    customFonts?: string[];
    autoFitDefault: boolean;
    defaultFontSize: number;
    defaultLineHeight: number;
    autoDiamondWrap: boolean;
    defaultStrokeWidth: number;
  };
  shortcuts: {
    approveNext: string;
    healingBrush: string;
    rectRepair: string;
    restoreBrush: string;
    peekRaw: string;
    bindings?: Record<string, string>;
  };
}

const STORAGE_KEY = 'mangaclean.atelier.settings.v1';

export const DEFAULT_PRESETS: StylePreset[] = [
  {
    id: 'natural-id',
    name: 'Natural Santai (Aku / Kamu)',
    sublabel: 'Dialog manga natural · konsisten aku/kamu',
    prompt:
      'Translate into natural, conversational everyday manga dialogue. Lock first/second-person pronouns consistently to aku/kamu unless hierarchy clearly demands otherwise. Match gendered words (e.g. perawan vs perjaka, cewek/cowok) strictly to the character shown in the panel. Keep recurring terms and punchlines identical across replies, and keep lines concise for speech bubbles.',
    builtin: true,
  },
  {
    id: 'casual-gaul',
    name: 'Kasual / Gaul (Gue / Lo)',
    sublabel: 'Komedi, slice of life, teman akrab',
    prompt:
      'Translate into lively, casual youthful manga slang. Lock pronouns consistently to gue/lo (or aku/kamu only if speaking politely to elders/strangers). Use visual context so character gender, slurs/teasing, and running jokes stay 100% consistent across every bubble without stiff textbook phrasing.',
    builtin: true,
  },
  {
    id: 'seinen-drama',
    name: 'Serius / Seinen & Drama',
    sublabel: 'Nuansa dewasa, monolog tajam, presisi istilah',
    prompt:
      'Translate in crisp, grounded, mature tone suited for seinen, psychological, or drama manga. Preserve understated subtext, internal monologues, and speaker relationships. Maintain strict consistency for terminology, names, pronouns, and character gender cues across pages.',
    builtin: true,
  },
  {
    id: 'action-shounen',
    name: 'Aksi / Shounen',
    sublabel: 'Dialog punchy, ekspresif, jurus & teriakan',
    prompt:
      'Translate with punchy, energetic, high-impact manga phrasing for battles and shounen dialogue. Keep technique names, ranks, and rival pronouns locked and consistent throughout the scene. Make exclamations short and dynamic to fit tight bubbles cleanly.',
    builtin: true,
  },
  {
    id: 'formal-historical',
    name: 'Formal / Klasik & Fantasi',
    sublabel: 'Bangsawan, sejarah, narasi rapi',
    prompt:
      'Use refined, polite standard register (saya/Anda or hamba/tuan where appropriate for nobility/historical/fantasy settings). Keep narration boxes composed and honorific hierarchies, titles, and gender references strictly consistent across the chapter.',
    builtin: true,
  },
  {
    id: 'faithful-literal',
    name: 'Akurat / Minim Adaptasi',
    sublabel: 'Setia teks sumber, minim improvisasi',
    prompt:
      'Stay faithful and accurate to the original phrasing and structure with minimal localization or slang. Still enforce strict cross-bubble consistency for pronouns, character gender, names, and repeated terms so replies never contradict prior lines.',
    builtin: true,
  },
];

export const LEGACY_PRESET_MAP: Record<string, string> = {
  'yuri-sol': 'natural-id',
  'seinen-detail': 'seinen-drama',
  'shounen-action': 'action-shounen',
  'formal-literary': 'formal-historical',
};

export function resolveTranslationPrompt(
  activePresetId: string,
  customPrompt: string,
  presets: StylePreset[] = DEFAULT_PRESETS,
): string {
  const normalizedId = LEGACY_PRESET_MAP[activePresetId] ?? activePresetId;
  if (normalizedId === 'custom') {
    return customPrompt.trim();
  }
  const match = presets.find(item => item.id === normalizedId);
  return (match ?? DEFAULT_PRESETS[0]).prompt;
}

export const DEFAULT_ATELIER_SETTINGS: AtelierSettings = {
  translate: {
    langPair: 'JA → ID',
    translationMode: 'per_page',
    providerName: 'gemini',
    model: 'gemini-3.5-flash-lite',
    modelStrategy: 'cheapest',
    autoPickCheapest: true,
    rememberKey: true,
    activePresetId: 'natural-id',
    customPrompt: '',
    presets: DEFAULT_PRESETS,
  },
  bubbleOcr: {
    detectionModel: 'majime_v2',
    yoloConfidence: 0.45,
    boxPadding: 4,
    autoMergeOverlapping: true,
    ocrEngine: 'ogkalu',
  },
  inpainting: {
    defaultEngine: 'lama',
    autoDilation: 2,
    autoWhiteHalo: true,
    vramPolicy: 'keep_in_vram',
  },
  appearance: {
    theme: 'sumi-dark',
    defaultExportFormat: 'cbz',
    exportFolder: '~/Yuchi/Exports',
    uiLanguage: 'id',
    autoSaveIntervalSec: 180,
  },
  typography: {
    defaultFont: 'Komika Text Kaps',
    defaultPresetSlot: 1,
    presetFonts: {
      1: 'Komika Text Kaps',
      2: 'Komika Text Tight',
      3: 'CCMeanwhile',
      4: 'Architects Daughter',
      5: 'Shadows Into Light',
    },
    customFonts: [],
    autoFitDefault: true,
    defaultFontSize: 22,
    defaultLineHeight: 1.15,
    autoDiamondWrap: true,
    defaultStrokeWidth: 2,
  },
  shortcuts: {
    approveNext: 'Ctrl+Enter',
    healingBrush: 'B',
    rectRepair: 'L',
    restoreBrush: 'W',
    peekRaw: 'Space',
    bindings: { ...DEFAULT_SHORTCUT_BINDINGS },
  },
};

export function loadAtelierSettings(): AtelierSettings {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULT_ATELIER_SETTINGS;
    const parsed = JSON.parse(raw) as Partial<AtelierSettings>;
    const rawPresetId = parsed.translate?.activePresetId || DEFAULT_ATELIER_SETTINGS.translate.activePresetId;
    const normalizedPresetId = LEGACY_PRESET_MAP[rawPresetId] ?? rawPresetId;
    const savedCustomPresets = Array.isArray(parsed.translate?.presets)
      ? parsed.translate.presets.filter(item => item && !item.builtin && !DEFAULT_PRESETS.some(d => d.id === item.id))
      : [];
    const mergedPresets = [...DEFAULT_PRESETS, ...savedCustomPresets];
    const hasPreset = normalizedPresetId === 'custom' || mergedPresets.some(item => item.id === normalizedPresetId);
    const savedBindings = parsed.shortcuts?.bindings && typeof parsed.shortcuts.bindings === 'object'
      ? parsed.shortcuts.bindings
      : {};
    return {
      translate: {
        ...DEFAULT_ATELIER_SETTINGS.translate,
        ...parsed.translate,
        activePresetId: hasPreset ? normalizedPresetId : DEFAULT_ATELIER_SETTINGS.translate.activePresetId,
        customPrompt: typeof parsed.translate?.customPrompt === 'string' ? parsed.translate.customPrompt : '',
        presets: mergedPresets,
      },
      bubbleOcr: {
        ...DEFAULT_ATELIER_SETTINGS.bubbleOcr,
        ...parsed.bubbleOcr,
        detectionModel:
          (parsed.bubbleOcr?.detectionModel === 'yolo_shima' || parsed.bubbleOcr?.detectionModel === 'majime_v1')
            ? 'majime_v2'
            : (parsed.bubbleOcr?.detectionModel ?? DEFAULT_ATELIER_SETTINGS.bubbleOcr.detectionModel),
      },
      inpainting: { ...DEFAULT_ATELIER_SETTINGS.inpainting, ...parsed.inpainting },
      appearance: { ...DEFAULT_ATELIER_SETTINGS.appearance, ...parsed.appearance, theme: 'sumi-dark' },
      typography: {
        ...DEFAULT_ATELIER_SETTINGS.typography,
        ...parsed.typography,
        presetFonts: {
          ...DEFAULT_ATELIER_SETTINGS.typography.presetFonts!,
          ...(parsed.typography?.presetFonts ?? {}),
        },
        customFonts: Array.isArray(parsed.typography?.customFonts)
          ? parsed.typography.customFonts.filter((item): item is string => typeof item === 'string' && item.trim().length > 0)
          : [],
      },
      shortcuts: {
        ...DEFAULT_ATELIER_SETTINGS.shortcuts,
        ...parsed.shortcuts,
        bindings: { ...DEFAULT_SHORTCUT_BINDINGS, ...savedBindings },
      },
    };
  } catch {
    return DEFAULT_ATELIER_SETTINGS;
  }
}

export function saveAtelierSettings(settings: AtelierSettings): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // Ignore storage quota errors
  }
}
