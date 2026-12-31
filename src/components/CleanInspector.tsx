import { useState, type ReactNode } from 'react';
import {
  Eraser,
  Lasso,
  Layers,
  Link2,
  Link2Off,
  Maximize2,
  Paintbrush,
  RotateCcw,
  SlidersHorizontal,
  Sparkles,
  Trash2,
  X,
} from 'lucide-react';
import {
  HfButton,
  HfDisclosureCard,
  HfLayerRow,
  HfScrubber,
  HfSegmented,
  HfToggle,
} from './ui/HyperFlowControls';

export type CleanAccordion = 'mask' | 'layers' | 'dimensions' | null;

export function CleanInspector({
  healEngineMode,
  onHealEngineMode,
  canScan,
  scanBusy,
  scopeAll = false,
  pageCount = 1,
  onToggleAll,
  onAutoCleanPage,
  hasManualStrokes,
  onApplyStrokes,
  onClearStrokes,
  canReCleanRegion,
  onReCleanRegion,
  lassoActiveTool = false,
  onActivateLasso,
  selectedLasso = null,
  uncleanedLassoCount = 0,
  totalLassoCount = 0,
  onCleanSelectedLasso,
  onCleanAllLasso,
  onDeleteSelectedLasso,
  healBrushMode,
  onHealBrushMode,
  brushRadius,
  onBrushRadius,
  brushHardness,
  onBrushHardness,
  dilation,
  onDilation,
  autoWhiteHalo = true,
  onAutoWhiteHalo,
  autoHealOnRelease,
  onAutoHealOnRelease,
  protectBorder = true,
  onProtectBorder,
  showMaskOverlay,
  onShowMaskOverlay,
  zenCollapse,
  onZenCollapse,
  layerOpacity,
  onLayerOpacityChange,
  showWorking,
  onToggleWorking,
  artworkLocked,
  onToggleArtworkLock,
  disabled,
  openCard,
  onOpenCard,
  dimensions,
  layersNode,
}: {
  healEngineMode: 'auto' | 'local' | 'ai';
  onHealEngineMode: (mode: 'auto' | 'local' | 'ai') => void;
  canScan: boolean;
  scanBusy: boolean;
  scopeAll?: boolean;
  pageCount?: number;
  onToggleAll?: () => void;
  onAutoCleanPage: () => void;
  hasManualStrokes: boolean;
  onApplyStrokes: () => void;
  onClearStrokes: () => void;
  canReCleanRegion: boolean;
  onReCleanRegion: () => void;
  lassoActiveTool?: boolean;
  onActivateLasso?: () => void;
  selectedLasso?: { id: string; number: number; cleaned: boolean } | null;
  uncleanedLassoCount?: number;
  totalLassoCount?: number;
  onCleanSelectedLasso?: () => void;
  onCleanAllLasso?: () => void;
  onDeleteSelectedLasso?: () => void;
  healBrushMode: 'add' | 'erase' | 'restore';
  onHealBrushMode: (mode: 'add' | 'erase' | 'restore') => void;
  brushRadius: number;
  onBrushRadius: (size: number) => void;
  brushHardness: number;
  onBrushHardness: (hardness: number) => void;
  dilation: number;
  onDilation: (px: number) => void;
  autoWhiteHalo?: boolean;
  onAutoWhiteHalo?: (next: boolean) => void;
  autoHealOnRelease: boolean;
  onAutoHealOnRelease: (next: boolean) => void;
  protectBorder?: boolean;
  onProtectBorder?: (next: boolean) => void;
  showMaskOverlay: boolean;
  onShowMaskOverlay: (next: boolean) => void;
  zenCollapse: boolean;
  onZenCollapse: (next: boolean) => void;
  layerOpacity: { working: number; mask: number; original: number };
  onLayerOpacityChange: (key: 'working' | 'mask' | 'original', value: number) => void;
  showWorking: boolean;
  onToggleWorking: () => void;
  artworkLocked: boolean;
  onToggleArtworkLock: () => void;
  disabled: boolean;
  openCard?: CleanAccordion;
  onOpenCard?: (next: CleanAccordion) => void;
  dimensions?: {
    width: string;
    height: string;
    docWidth: number;
    docHeight: number;
    lockAspect: boolean;
    scopeAll: boolean;
    valid: boolean;
    dirty: boolean;
    onWidthChange: (val: string) => void;
    onHeightChange: (val: string) => void;
    onToggleLock: () => void;
    onApply: () => void;
    onReset: () => void;
  };
  layersNode?: ReactNode;
}) {
  const [internalOpen, setInternalOpen] = useState<CleanAccordion>(null);
  const activeCard = openCard !== undefined ? openCard : internalOpen;
  const setActiveCard = (next: CleanAccordion) => {
    if (onOpenCard) onOpenCard(next);
    else setInternalOpen(next);
  };

  const toggleCard = (id: Exclude<CleanAccordion, null>) => {
    setActiveCard(activeCard === id ? null : id);
  };

  return (
    <>
      <div className="hf-inspector-head">
        <h2 className="hf-inspector-title">Clean &amp; Inpaint</h2>
        {canReCleanRegion && (
          <HfButton
            variant="ghost"
            disabled={disabled}
            onClick={onReCleanRegion}
            title="Re-clean selected region"
            style={{ height: 28, minHeight: 28, padding: '0 8px' }}
          >
            <RotateCcw size={13} strokeWidth={1.5} aria-hidden="true" />
            <span>Re-Clean</span>
          </HfButton>
        )}
      </div>

      <div className="yw-clean-stack">
      {/* Card 1: Deteksi & Bersihkan */}
      <div className="yw-clean-card">
        <div className="yw-clean-card-head">
          <span className="yw-clean-card-title">1. Deteksi &amp; Bersihkan</span>
        </div>

        {onToggleAll && (
          <div className="yw-clean-field">
            <span className="yw-clean-field-label">Cakupan</span>
            <HfSegmented<'1p' | 'all'>
              value={scopeAll && pageCount > 1 ? 'all' : '1p'}
              ariaLabel="Cakupan deteksi dan pembersihan"
              compact
              disabled={!canScan || disabled}
              options={[
                { value: '1p', label: '1 Halaman', title: 'Terapkan hanya pada halaman aktif' },
                {
                  value: 'all',
                  label: `Semua (${pageCount})`,
                  title: 'Terapkan pada seluruh halaman chapter',
                  disabled: pageCount < 2,
                },
              ]}
              onChange={next => {
                if ((next === 'all') !== (scopeAll && pageCount > 1)) onToggleAll();
              }}
            />
          </div>
        )}

        <div className="yw-clean-field">
          <span className="yw-clean-field-label">Engine</span>
          <HfSegmented<'auto' | 'local' | 'ai'>
            value={healEngineMode}
            ariaLabel="Inpaint engine"
            disabled={disabled}
            options={[
              { value: 'auto', label: 'Auto LaMa', title: 'Local Screentone + LaMa ONNX' },
              { value: 'local', label: 'Local', title: 'Fast local structure & LaMa ONNX' },
              { value: 'ai', label: 'AI Art', title: 'AI lineart reconstruction for complex art' },
            ]}
            onChange={onHealEngineMode}
          />
        </div>

        {/* Strictly 1 Primary Vermilion CTA on Clean screen */}
        {hasManualStrokes ? (
          <div style={{ display: 'flex', gap: 6 }}>
            <HfButton
              variant="primary"
              disabled={disabled}
              onClick={onApplyStrokes}
              style={{ flex: 1 }}
              title="Apply spot clean to painted strokes"
            >
              <Sparkles size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>Remove Mask</span>
            </HfButton>
            <HfButton
              variant="secondary"
              disabled={disabled}
              onClick={onClearStrokes}
              aria-label="Clear mask strokes"
              title="Clear mask strokes"
              style={{ width: 36, height: 36, minHeight: 36, padding: 0 }}
            >
              <X size={15} strokeWidth={1.5} aria-hidden="true" />
            </HfButton>
          </div>
        ) : (
          <HfButton
            variant="primary"
            disabled={!canScan || disabled}
            onClick={onAutoCleanPage}
            shortcut="D"
            style={{ width: '100%' }}
            title={scopeAll ? 'Detect and clean bubbles on all pages (D)' : 'Detect and clean bubbles on page (D)'}
          >
            <Sparkles size={14} strokeWidth={1.75} aria-hidden="true" />
            <span>{scanBusy ? (scopeAll ? 'Cleaning All Pages…' : 'Cleaning Page…') : (scopeAll ? 'Auto-Clean All Pages' : 'Auto-Clean Page')}</span>
          </HfButton>
        )}

        {/* Dedicated Lasso / Manual Bubble Box Section */}
        {onActivateLasso && (
          selectedLasso || uncleanedLassoCount > 0 ? (
            <div className="hf-lasso-card">
              <div className="hf-lasso-card-head">
                <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                  <Lasso size={13} strokeWidth={1.75} aria-hidden="true" />
                  <span>
                    {selectedLasso
                      ? `Lasso #${String(selectedLasso.number).padStart(2, '0')}`
                      : `${uncleanedLassoCount} Kotak Lasso`}
                  </span>
                </span>
                <span className="hf-lasso-card-status">
                  {selectedLasso
                    ? (selectedLasso.cleaned ? 'Sudah bersih' : 'Atur & hapus')
                    : 'Siap dihapus'}
                </span>
              </div>
              <div style={{ display: 'flex', gap: 6 }}>
                <HfButton
                  variant="secondary"
                  disabled={disabled}
                  onClick={selectedLasso && onCleanSelectedLasso ? onCleanSelectedLasso : onCleanAllLasso}
                  shortcut="H"
                  style={{ flex: 1 }}
                  title={
                    selectedLasso
                      ? (selectedLasso.cleaned ? 'Bersihkan ulang kotak Lasso ini (H)' : 'Hapus teks/isi di dalam kotak Lasso yang dipilih (H)')
                      : 'Hapus isi semua kotak Lasso yang belum dibersihkan (H)'
                  }
                >
                  <Sparkles size={13} strokeWidth={1.75} aria-hidden="true" />
                  <span>
                    {selectedLasso
                      ? (selectedLasso.cleaned ? 'Hapus Ulang Lasso' : 'Hapus Isi Lasso')
                      : `Hapus Semua Lasso (${uncleanedLassoCount})`}
                  </span>
                </HfButton>
                <HfButton
                  variant="ghost"
                  disabled={disabled}
                  onClick={onActivateLasso}
                  aria-label="Tambah kotak Lasso baru (L)"
                  title="Gambar kotak Lasso baru (L)"
                  style={{ width: 34, height: 34, minHeight: 34, padding: 0 }}
                >
                  <Lasso size={14} strokeWidth={1.6} aria-hidden="true" />
                </HfButton>
                {selectedLasso && onDeleteSelectedLasso && (
                  <HfButton
                    variant="ghost"
                    disabled={disabled}
                    onClick={onDeleteSelectedLasso}
                    aria-label="Hapus kotak Lasso"
                    title={selectedLasso.cleaned ? 'Hapus kotak Lasso & kembalikan piksel asli' : 'Hapus penanda kotak Lasso'}
                    style={{ width: 34, height: 34, minHeight: 34, padding: 0 }}
                  >
                    <Trash2 size={14} strokeWidth={1.6} aria-hidden="true" />
                  </HfButton>
                )}
              </div>
              {selectedLasso && uncleanedLassoCount > 1 && onCleanAllLasso && (
                <HfButton
                  variant="ghost"
                  disabled={disabled}
                  onClick={onCleanAllLasso}
                  style={{ width: '100%', height: 28, minHeight: 28, fontSize: 11.5 }}
                  title="Bersihkan semua kotak Lasso yang belum dihapus dalam satu klik"
                >
                  <Sparkles size={12} strokeWidth={1.6} aria-hidden="true" />
                  <span>Hapus Semua Lasso ({uncleanedLassoCount})</span>
                </HfButton>
              )}
            </div>
          ) : (
            <HfButton
              variant="secondary"
              disabled={disabled}
              onClick={onActivateLasso}
              shortcut="L"
              style={{
                width: '100%',
                borderColor: lassoActiveTool ? 'var(--yh-accent)' : undefined,
                background: lassoActiveTool ? 'var(--yh-accent-soft)' : undefined,
                color: lassoActiveTool ? 'var(--yh-text)' : undefined,
              }}
              title="Gambar kotak penanda Lasso (L), atur ukurannya, lalu klik Hapus Isi Lasso"
            >
              <Lasso size={14} strokeWidth={1.6} aria-hidden="true" />
              <span>
                {lassoActiveTool
                  ? 'Mode Lasso Aktif — Tarik Kotak…'
                  : (totalLassoCount > 0 ? `Tambah Kotak Lasso (${totalLassoCount})` : 'Kotak Lasso Manual')}
              </span>
            </HfButton>
          )
        )}
      </div>

      {/* Card 2: Spot Brush */}
      <div className="yw-clean-card">
        <div className="yw-clean-card-head">
          <span className="yw-clean-card-title">2. Spot Brush</span>
        </div>
        <HfSegmented<'add' | 'erase' | 'restore'>
          value={healBrushMode}
          ariaLabel="Spot brush mode"
          disabled={disabled}
          options={[
            {
              value: 'add',
              label: (
                <>
                  <Paintbrush size={13} strokeWidth={1.5} aria-hidden="true" />
                  <span>Brush</span>
                </>
              ),
              title: 'Paint healing mask (B)',
            },
            {
              value: 'erase',
              label: (
                <>
                  <Eraser size={13} strokeWidth={1.5} aria-hidden="true" />
                  <span>Eraser</span>
                </>
              ),
              title: 'Erase healing mask (E)',
            },
            {
              value: 'restore',
              label: (
                <>
                  <RotateCcw size={13} strokeWidth={1.5} aria-hidden="true" />
                  <span>Restore</span>
                </>
              ),
              title: 'Restore Original · Kembalikan piksel dari gambar asli (Original)',
            },
          ]}
          onChange={onHealBrushMode}
        />

        <HfScrubber
          label="Size"
          value={brushRadius}
          min={4}
          max={120}
          step={1}
          unit="px"
          disabled={disabled}
          onChange={onBrushRadius}
        />

        <HfScrubber
          label="Hardness"
          value={brushHardness}
          min={0}
          max={100}
          step={5}
          unit="%"
          disabled={disabled}
          onChange={onBrushHardness}
        />
      </div>

      {/* Card 3: Lanjutan (Disclosures grouped cleanly) */}
      <div className="yw-clean-card">
        <div className="yw-clean-card-head">
          <span className="yw-clean-card-title">3. Lanjutan</span>
        </div>
        <HfDisclosureCard
          title="Mask & behavior"
          icon={<SlidersHorizontal size={15} strokeWidth={1.5} />}
          open={activeCard === 'mask'}
          onToggle={() => toggleCard('mask')}
        >
          <HfScrubber
            label="Mask expand"
            value={dilation}
            min={0}
            max={12}
            step={1}
            unit="px"
            disabled={disabled}
            onChange={onDilation}
          />
          {onAutoWhiteHalo && (
            <HfToggle
              label="Auto White-Halo (screentone)"
              checked={autoWhiteHalo}
              disabled={disabled}
              onChange={onAutoWhiteHalo}
            />
          )}
          <HfToggle
            label="Instant erase on Lasso release"
            checked={autoHealOnRelease}
            disabled={disabled}
            onChange={onAutoHealOnRelease}
          />
          {onProtectBorder && (
            <HfToggle
              label="Protect bubble border"
              checked={protectBorder}
              disabled={disabled}
              onChange={onProtectBorder}
            />
          )}
          <HfToggle
            label="Show mask overlay"
            checked={showMaskOverlay}
            disabled={disabled}
            onChange={onShowMaskOverlay}
          />
          <HfToggle
            label="Zen collapse while painting"
            checked={zenCollapse}
            disabled={disabled}
            onChange={onZenCollapse}
          />
        </HfDisclosureCard>

        <HfDisclosureCard
          title="Page layers"
          icon={<Layers size={15} strokeWidth={1.5} />}
          open={activeCard === 'layers'}
          onToggle={() => toggleCard('layers')}
        >
          {layersNode ?? (
            <>
              <HfLayerRow
                name="Cleaned / Inpainted"
                visible={showWorking}
                opacity={layerOpacity.working}
                onToggleVisible={onToggleWorking}
                onOpacityChange={next => onLayerOpacityChange('working', next)}
              />
              <HfLayerRow
                name="Manual Heal Mask"
                visible={showMaskOverlay}
                opacity={layerOpacity.mask}
                onToggleVisible={() => onShowMaskOverlay(!showMaskOverlay)}
                onOpacityChange={next => onLayerOpacityChange('mask', next)}
              />
              <HfLayerRow
                name="Original Raw Scan"
                visible={true}
                lockable
                locked={artworkLocked}
                opacity={layerOpacity.original}
                onToggleVisible={() => {}}
                onToggleLock={onToggleArtworkLock}
                onOpacityChange={next => onLayerOpacityChange('original', next)}
              />
            </>
          )}
        </HfDisclosureCard>

        {dimensions && (
          <HfDisclosureCard
            title="Page dimensions"
            icon={<Maximize2 size={15} strokeWidth={1.5} />}
            open={activeCard === 'dimensions'}
            onToggle={() => toggleCard('dimensions')}
          >
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', fontSize: 11, color: 'var(--text-muted)' }}>
              <span>Canvas size</span>
              <span style={{ fontFamily: 'var(--font-mono)', color: 'var(--text-secondary)' }}>
                {dimensions.scopeAll ? 'All pages' : `${dimensions.docWidth} × ${dimensions.docHeight}`}
              </span>
            </div>
            <div style={{ display: 'flex', alignItems: 'flex-end', gap: 6 }}>
              <label style={{ display: 'flex', flexDirection: 'column', gap: 4, flex: 1, margin: 0 }}>
                <span className="hf-group-caption">Width</span>
                <input
                  type="number"
                  aria-label="Page width (px)"
                  min={64}
                  max={12000}
                  value={dimensions.width}
                  disabled={disabled}
                  onChange={e => dimensions.onWidthChange(e.target.value)}
                  style={{
                    height: 32,
                    borderRadius: 'var(--radius-control)',
                    background: 'var(--bg-control)',
                    border: '1px solid var(--border-control)',
                    color: 'var(--text-primary)',
                    fontFamily: 'var(--font-mono)',
                    fontSize: 12,
                    textAlign: 'center',
                    padding: '0 8px',
                  }}
                />
              </label>
              <button
                type="button"
                aria-label="Lock aspect ratio"
                aria-pressed={dimensions.lockAspect}
                disabled={disabled}
                onClick={dimensions.onToggleLock}
                title={dimensions.lockAspect ? 'Aspect ratio locked' : 'Aspect ratio unlocked'}
                className={`hf-icon-btn ${dimensions.lockAspect ? 'is-active' : ''}`}
              >
                {dimensions.lockAspect ? <Link2 size={14} strokeWidth={1.5} /> : <Link2Off size={14} strokeWidth={1.5} />}
              </button>
              <label style={{ display: 'flex', flexDirection: 'column', gap: 4, flex: 1, margin: 0 }}>
                <span className="hf-group-caption">Height</span>
                <input
                  type="number"
                  aria-label="Page height (px)"
                  min={64}
                  max={12000}
                  value={dimensions.height}
                  disabled={disabled}
                  onChange={e => dimensions.onHeightChange(e.target.value)}
                  style={{
                    height: 32,
                    borderRadius: 'var(--radius-control)',
                    background: 'var(--bg-control)',
                    border: '1px solid var(--border-control)',
                    color: 'var(--text-primary)',
                    fontFamily: 'var(--font-mono)',
                    fontSize: 12,
                    textAlign: 'center',
                    padding: '0 8px',
                  }}
                />
              </label>
            </div>
            <div style={{ display: 'flex', gap: 6 }}>
              <HfButton
                variant="secondary"
                disabled={disabled || !dimensions.valid || (!dimensions.dirty && !dimensions.scopeAll)}
                onClick={dimensions.onApply}
                style={{ flex: 1 }}
              >
                Apply
              </HfButton>
              <HfButton
                variant="ghost"
                disabled={disabled || !dimensions.dirty}
                onClick={dimensions.onReset}
              >
                Reset
              </HfButton>
            </div>
          </HfDisclosureCard>
        )}
      </div>
      </div>
    </>
  );
}
