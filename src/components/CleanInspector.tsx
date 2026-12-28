import { useState, type ReactNode } from 'react';
import {
  Eraser,
  Layers,
  Link2,
  Link2Off,
  Maximize2,
  Paintbrush,
  RotateCcw,
  SlidersHorizontal,
  Sparkles,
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
  onAutoCleanPage,
  hasManualStrokes,
  onApplyStrokes,
  onClearStrokes,
  canReCleanRegion,
  onReCleanRegion,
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
  onAutoCleanPage: () => void;
  hasManualStrokes: boolean;
  onApplyStrokes: () => void;
  onClearStrokes: () => void;
  canReCleanRegion: boolean;
  onReCleanRegion: () => void;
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

      {/* Engine Section (Fixed position — 0px shift when disclosures expand) */}
      <div className="hf-inspector-section">
        <span className="hf-section-label">Engine</span>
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
      </div>

      <div className="hf-inspector-divider" />

      {/* Spot Brush Section (Fixed position — neutral scrubbers & segmented) */}
      <div className="hf-inspector-section">
        <span className="hf-section-label">Spot brush</span>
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

      {/* Inline Downward Accordion Cards (mutually exclusive, 0px shift of controls above) */}
      <div className="hf-inspector-scroll">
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
            label="Auto-Heal on release"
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
    </>
  );
}
