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
