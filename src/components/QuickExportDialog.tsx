import { useMemo, useState, type ReactNode } from 'react';
import { Download, FileArchive, FileText, Layers, Trash2, X } from 'lucide-react';
import { ModalFrame } from './PreferencesDialog';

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

  const [exportTab, setExportTab] = useState<'quick' | 'presets' | 'editor'>('quick');

  const scopeSelectorNode = hasMultiplePages ? (
    <div className="inline-flex rounded-md bg-[#0C0C0E] border border-[#2A2A32] p-0.5">
      <button
        type="button"
        onClick={() => setPageMode('all')}
        className={`px-2.5 h-6 rounded text-[11px] font-medium border-0 cursor-pointer transition-colors ${
          pageMode === 'all'
            ? 'bg-[#2563EB] text-white font-semibold'
            : 'bg-transparent text-[#A3A3AE] hover:text-white'
        }`}
      >
        Semua ({totalPages})
      </button>
      <button
        type="button"
        onClick={() => setPageMode('custom')}
        className={`px-2.5 h-6 rounded text-[11px] font-medium border-0 cursor-pointer transition-colors ${
          pageMode === 'custom'
            ? 'bg-[#2563EB] text-white font-semibold'
            : 'bg-transparent text-[#A3A3AE] hover:text-white'
        }`}
      >
        Pilih
      </button>
    </div>
  ) : null;

  const customRangePanelNode =
    hasMultiplePages && pageMode === 'custom' ? (
      <div className="flex flex-col gap-2 p-2.5 rounded-lg bg-[#0E0E12] border border-[#2A2A32]">
        <div className="flex items-center gap-1.5">
          <input
            type="text"
            value={rangeInput}
            onChange={e => setRangeInput(e.target.value)}
            placeholder="Contoh: 1-4, 8"
            aria-label="Pilih nomor halaman ekspor"
            className="flex-1 h-8 px-2.5 rounded-md bg-[#16161C] border border-[#2E2E3A] text-[12px] text-[#F4F4F6] font-mono outline-none focus:border-[#60A5FA]"
          />
          {currentPageNumber && (
            <button
              type="button"
              onClick={() => setRangeInput(String(currentPageNumber))}
              className="h-8 px-2 rounded-md bg-[#1B1B22] hover:bg-[#24242E] border border-[#2E2E3A] text-[11px] text-[#D4D4DC] cursor-pointer shrink-0"
              title="Hanya halaman aktif"
            >
              Hal. {currentPageNumber}
            </button>
          )}
          <button
            type="button"
            onClick={() => setRangeInput('')}
            className="h-8 px-2 rounded-md bg-[#1B1B22] hover:bg-[#24242E] border border-[#2E2E3A] text-[11px] text-[#A3A3AE] hover:text-white cursor-pointer shrink-0"
          >
            Reset
          </button>
        </div>

        {totalPages <= 60 && (
          <div className="flex flex-wrap gap-1 max-h-[76px] overflow-y-auto pr-0.5">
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
                      ? 'bg-[#2563EB]/25 border-[#60A5FA] text-white font-semibold'
                      : 'bg-[#15151B] border-[#282833] text-[#9A9AA8] hover:text-white hover:border-[#3E3E4E]'
                  }`}
                >
                  {pageNum}
                </button>
              );
            })}
          </div>
        )}

        <span className={`text-[11px] ${selectedPages.length > 0 ? 'text-[#9A9AA8]' : 'text-[#FBBF24]'}`}>
          {selectedPages.length > 0
            ? `${selectedPages.length} halaman dipilih (${effectiveRange})`
            : 'Pilih minimal 1 halaman.'}
        </span>
      </div>
    ) : null;

  return (
    <ModalFrame title="Ekspor" onClose={onClose} className="atelier-settings-modal">
      <div className="w-[436px] max-w-[94vw] max-h-[calc(100dvh-48px)] bg-[#141418] border border-[#2A2A32] rounded-xl shadow-2xl overflow-hidden flex flex-col text-[#F2F2F4]">
        {/* Minimalist Header */}
        <div className="h-[46px] px-4 border-b border-[#24242C] flex items-center justify-between gap-2 bg-[#111115] shrink-0">
          <div className="flex items-center gap-2">
            <h2 className="text-[14px] font-semibold m-0 text-[#F4F4F6]">Ekspor</h2>
            <span className="text-[11px] font-mono px-1.5 py-0.5 rounded bg-[#1B1B22] border border-[#2C2C36] text-[#A3A3AE]">
              {width} × {height}
            </span>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Tutup Ekspor"
            className="w-7 h-7 rounded-md grid place-items-center text-[#A3A3AE] hover:text-white hover:bg-[#1E1E26] bg-transparent border-0 cursor-pointer"
          >
            <X size={15} />
          </button>
        </div>

        {/* Clean 3-Tab Switcher */}
        <div className="px-4 pt-3 pb-1 shrink-0">
          <div className="grid grid-cols-3 gap-1 p-1 rounded-lg bg-[#0C0C0E] border border-[#262630]" role="tablist" aria-label="Kategori ekspor">
            <button
              type="button"
              role="tab"
              aria-selected={exportTab === 'quick'}
              onClick={() => setExportTab('quick')}
              className={`h-7 rounded-md text-[12px] font-medium border-0 cursor-pointer transition-colors ${
                exportTab === 'quick'
                  ? 'bg-[#1E2638] text-white font-semibold shadow-[inset_0_0_0_1px_rgba(96,165,250,0.48)]'
                  : 'bg-transparent text-[#A3A3AE] hover:text-white'
              }`}
            >
              Cepat
            </button>
            {onRunExportPreset && (
              <button
                type="button"
                role="tab"
                aria-selected={exportTab === 'presets'}
                onClick={() => setExportTab('presets')}
                className={`h-7 rounded-md text-[12px] font-medium border-0 cursor-pointer transition-colors ${
                  exportTab === 'presets'
                    ? 'bg-[#1E2638] text-white font-semibold shadow-[inset_0_0_0_1px_rgba(96,165,250,0.48)]'
                    : 'bg-transparent text-[#A3A3AE] hover:text-white'
                }`}
              >
                Preset
              </button>
            )}
            {showLayeredSection && (
              <button
                type="button"
                role="tab"
                aria-selected={exportTab === 'editor'}
                onClick={() => setExportTab('editor')}
                className={`h-7 rounded-md text-[12px] font-medium border-0 cursor-pointer transition-colors ${
                  exportTab === 'editor'
                    ? 'bg-[#1E2638] text-white font-semibold shadow-[inset_0_0_0_1px_rgba(96,165,250,0.48)]'
                    : 'bg-transparent text-[#A3A3AE] hover:text-white'
                }`}
              >
                Editor
              </button>
            )}
          </div>
        </div>

        {/* Tab Content */}
        <div key={exportTab} className="p-4 pt-3 flex flex-col gap-3.5 overflow-y-auto overscroll-contain min-h-0 yw-tab-pane">
          {typographyNotice}

          {exportTab === 'quick' && (
            <>
              {/* Current Page */}
              <div className="flex flex-col gap-2">
                <span className="text-[11px] font-semibold uppercase tracking-[0.06em] text-[#A3A3AE]">
                  Halaman Aktif
                </span>
                <div className="grid grid-cols-2 gap-2">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => onExport('png')}
                    className="h-9 rounded-lg bg-[#2563EB] hover:bg-[#1D4ED8] disabled:opacity-50 text-white text-[12.5px] font-semibold flex items-center justify-center gap-1.5 border-0 cursor-pointer transition-colors"
                  >
                    <Download size={14} /> Export .PNG
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => onExport('jpeg')}
                    className="h-9 rounded-lg bg-[#1C1C24] hover:bg-[#262632] disabled:opacity-50 border border-[#32323E] text-[#F2F2F4] text-[12.5px] font-medium flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                  >
                    <Download size={14} /> Export .JPG
                  </button>
                </div>
              </div>

              {/* Chapter Package */}
              {showPackageSection && (
                <div className="flex flex-col gap-2.5 pt-3 border-t border-[#24242C]">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] font-semibold uppercase tracking-[0.06em] text-[#A3A3AE]">
                      {hasMultiplePages ? `Paket (${batchLabelSuffix})` : 'Paket Dokumen'}
                    </span>
                    {scopeSelectorNode}
                  </div>

                  {customRangePanelNode}

                  <div className="grid grid-cols-2 gap-2">
                    {onExportCbz && (
                      <button
                        type="button"
                        disabled={batchDisabled}
                        onClick={() => onExportCbz('png', effectiveRange)}
                        className="h-9 rounded-lg bg-[#1B1B22] hover:bg-[#24242E] disabled:opacity-50 border border-[#2E2E3A] text-[#F2F2F4] text-[12px] font-medium flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                      >
                        <FileArchive size={14} className="text-[#FBBF24]" /> .CBZ
                      </button>
                    )}
                    {onExportPdf && (
                      <button
                        type="button"
                        disabled={batchDisabled}
                        onClick={() => onExportPdf(pkgScope, effectiveRange)}
                        className="h-9 rounded-lg bg-[#1B1B22] hover:bg-[#24242E] disabled:opacity-50 border border-[#2E2E3A] text-[#F2F2F4] text-[12px] font-medium flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                      >
                        <FileText size={14} className="text-[#60A5FA]" /> .PDF
                      </button>
                    )}
                    {onExportZip && (
                      <button
                        type="button"
                        disabled={batchDisabled}
                        onClick={() => onExportZip('png', effectiveRange)}
                        className="h-9 rounded-lg bg-[#1B1B22] hover:bg-[#24242E] disabled:opacity-50 border border-[#2E2E3A] text-[#F2F2F4] text-[12px] font-medium flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                      >
                        <Download size={14} className="text-[#A3A3AE]" /> .ZIP (PNG)
                      </button>
                    )}
                    {hasMultiplePages && onExportPages && (
                      <button
                        type="button"
                        disabled={batchDisabled}
                        onClick={() => onExportPages('png', effectiveRange)}
                        className="h-9 rounded-lg bg-[#1B1B22] hover:bg-[#24242E] disabled:opacity-50 border border-[#2E2E3A] text-[#F2F2F4] text-[12px] font-medium flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                      >
                        <Download size={14} className="text-[#A3A3AE]" /> Ke Folder
                      </button>
                    )}
                  </div>

                  {onExportYuiPack && (
                    <button
                      type="button"
                      disabled={batchDisabled}
                      onClick={() => onExportYuiPack(effectiveRange)}
                      title="Kemas seluruh halaman proyek (Raw, Clean, Mask, Typeset) jadi 1 berkas .yuipack"
                      className="h-9 rounded-lg bg-[#17171D] hover:bg-[#21212A] disabled:opacity-50 border border-[#363644] text-[#F2F2F4] text-[12px] font-medium flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                    >
                      <FileArchive size={14} className="text-[#60A5FA]" /> Paket Proyek (.yuipack)
                    </button>
                  )}
                </div>
              )}
            </>
          )}

          {exportTab === 'presets' && onRunExportPreset && (
            <div className="flex flex-col gap-2.5">
              <div className="flex items-center justify-between gap-2">
                {scopeSelectorNode ?? (
                  <span className="text-[11px] font-semibold uppercase tracking-[0.06em] text-[#A3A3AE]">
                    Preset 1-Klik
                  </span>
                )}
                <button
                  type="button"
                  onClick={() => setCreatingPreset(v => !v)}
                  className="text-[11.5px] font-medium text-[#60A5FA] hover:text-white bg-transparent border-0 cursor-pointer p-0"
                >
                  {creatingPreset ? 'Batal' : '+ Buat Preset'}
                </button>
              </div>

              {customRangePanelNode}

              {creatingPreset && (
                <div className="p-2.5 rounded-lg bg-[#0E0E12] border border-[#2A2A32] flex flex-col gap-2">
                  <input
                    type="text"
                    value={newPresetName}
                    onChange={e => setNewPresetName(e.target.value)}
                    placeholder="Nama preset (mis. Rilis Web + PDF)"
                    className="h-8 px-2.5 rounded-md bg-[#16161C] border border-[#2E2E3A] text-[12px] text-white outline-none focus:border-[#60A5FA]"
                  />
                  <div className="flex flex-wrap gap-1">
                    {(Object.keys(EXPORT_FORMAT_LABELS) as ExportBatchFormat[]).map(fmt => {
                      const on = newPresetFormats.includes(fmt);
                      return (
                        <button
                          key={fmt}
                          type="button"
                          onClick={() => togglePresetFormat(fmt)}
                          className={`px-2 h-6 rounded text-[11px] border cursor-pointer transition-colors ${
                            on
                              ? 'bg-[#2563EB]/25 border-[#60A5FA] text-white font-medium'
                              : 'bg-[#16161C] border-[#2A2A34] text-[#A3A3AE] hover:text-white'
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
                    className="h-8 rounded-md bg-[#2563EB] hover:bg-[#1D4ED8] disabled:opacity-40 text-white text-[12px] font-semibold border-0 cursor-pointer"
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
                      className="flex-1 h-9 px-3 rounded-lg bg-[#1B1B22] hover:bg-[#24242E] disabled:opacity-50 border border-[#2E2E3A] text-[#F2F2F4] text-[12px] font-medium flex items-center justify-between gap-2 cursor-pointer transition-colors"
                    >
                      <span className="truncate">{preset.name}</span>
                      <span className="text-[10.5px] font-mono text-[#9A9AA8] shrink-0">
                        {preset.formats.map(f => EXPORT_FORMAT_LABELS[f]).join(' + ')}
                      </span>
                    </button>
                    {!preset.builtin && (
                      <button
                        type="button"
                        aria-label={`Hapus preset ${preset.name}`}
                        onClick={() => deleteCustomPreset(preset.id)}
                        className="h-9 w-8 rounded-lg grid place-items-center bg-[#18181F] hover:bg-[#2D1A21] border border-[#2E2E3A] text-[#9A9AA8] hover:text-[#FB5A75] cursor-pointer"
                      >
                        <Trash2 size={13} />
                      </button>
                    )}
                  </div>
                ))}
              </div>
            </div>
          )}

          {exportTab === 'editor' && showLayeredSection && (
            <div className="flex flex-col gap-3">
              <div className="flex flex-col gap-2">
                <span className="text-[11px] font-semibold uppercase tracking-[0.06em] text-[#A3A3AE]">
                  Halaman Aktif (Layered)
                </span>
                <div className="grid grid-cols-2 gap-2">
                  {onExportKrita && (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => onExportKrita('page')}
                      title="OpenRaster (.ora) 4 layer untuk Krita"
                      className="h-9 rounded-lg bg-[#1B1B22] hover:bg-[#24242E] disabled:opacity-50 border border-[#32323E] text-[#F2F2F4] text-[12px] font-semibold flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                    >
                      <Layers size={14} className="text-[#60A5FA]" /> Krita (.ora)
                    </button>
                  )}
                  {onExportPsd && (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => onExportPsd('page')}
                      title="Layered .PSD untuk Photoshop, CSP, Photopea & Krita"
                      className="h-9 rounded-lg bg-[#1B1B22] hover:bg-[#24242E] disabled:opacity-50 border border-[#32323E] text-[#F2F2F4] text-[12px] font-semibold flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                    >
                      <Layers size={14} className="text-[#D4D4DE]" /> Layered .PSD
                    </button>
                  )}
                </div>
              </div>

              {hasMultiplePages && (
                <div className="flex flex-col gap-2 pt-3 border-t border-[#24242C]">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] font-semibold uppercase tracking-[0.06em] text-[#A3A3AE]">
                      Batch Layered ({batchLabelSuffix})
                    </span>
                    {scopeSelectorNode}
                  </div>
                  {customRangePanelNode}
                  <div className="grid grid-cols-2 gap-2">
                    {onExportKrita && (
                      <button
                        type="button"
                        disabled={batchDisabled}
                        onClick={() => onExportKrita('chapter', effectiveRange)}
                        className="h-9 rounded-lg bg-[#17171D] hover:bg-[#22222C] disabled:opacity-50 border border-[#2C2C36] text-[#D4D4DC] hover:text-white text-[11.5px] font-medium flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                      >
                        <Layers size={13} /> {pageMode === 'custom' ? 'Krita Terpilih (.zip)' : 'Semua Krita (.zip)'}
                      </button>
                    )}
                    {onExportPsd && (
                      <button
                        type="button"
                        disabled={batchDisabled}
                        onClick={() => onExportPsd('chapter', effectiveRange)}
                        className="h-9 rounded-lg bg-[#17171D] hover:bg-[#22222C] disabled:opacity-50 border border-[#2C2C36] text-[#D4D4DC] hover:text-white text-[11.5px] font-medium flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                      >
                        <Layers size={13} /> {pageMode === 'custom' ? 'PSD Terpilih (.zip)' : 'Semua .PSD (.zip)'}
                      </button>
                    )}
                  </div>
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </ModalFrame>
  );
}
