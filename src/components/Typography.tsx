import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import {
  AlertTriangle,
  AlignCenter,
  AlignLeft,
  AlignRight,
  Bold,
  ChevronLeft,
  ChevronRight,
  Italic,
  SlidersHorizontal,
} from 'lucide-react';
import type { Api, Dialogue, DialogueStyle, FontEntry, LayerPatch, TypographyRender } from '../api';
import { FontBrowser } from './FontBrowser';
import type { Point } from '../ui/viewport';
import {
  cardDialogue,
  manualFontSizePatch,
  shouldAutoRotateVerticalStrip,
  type TypographySession,
} from '../ui/typography';
import { TextRegionOverlay } from './TextRegionOverlay';
import {
  HfColorSwatch,
  HfDisclosureCard,
  HfScrubber,
  HfSegmented,
  HfToggle,
  HfToggleSwatch,
} from './ui/HyperFlowControls';

export interface TypographyPreset {
  slot: 1 | 2 | 3 | 4 | 5;
  name: string;
  patch: Partial<Dialogue>;
  style: DialogueStyle;
}

export const TYPOGRAPHY_PRESETS: ReadonlyArray<TypographyPreset> = [
  {
    slot: 1,
    name: 'Dialog',
    patch: { family: 'Komika Text Kaps', size: 26, weight: 700, minimum_size: 8, padding: 2, color: '#111216', alignment: 'center', auto_fit: true },
    style: { italic: false, line_height: 0.94, letter_spacing: -0.2, stroke_width: 0, stroke_color: '#FFFFFF' },
  },
  {
    slot: 2,
    name: 'Shout',
    patch: { size: 28, weight: 700, minimum_size: 8, color: '#111216', alignment: 'center', auto_fit: true },
    style: { italic: false, line_height: 0.96, letter_spacing: 0.2, stroke_width: 2.5, stroke_color: '#FFFFFF' },
  },
  {
    slot: 3,
    name: 'Whisper',
    patch: { size: 16, weight: 400, minimum_size: 8, color: '#3A3D45', alignment: 'center', auto_fit: true },
    style: { italic: true, line_height: 1.05, letter_spacing: 0.1, stroke_width: 0, stroke_color: '#FFFFFF' },
  },
  {
    slot: 4,
    name: 'Narration',
    patch: { size: 18, weight: 400, minimum_size: 8, color: '#111216', alignment: 'left', auto_fit: true },
    style: { italic: false, line_height: 1.12, letter_spacing: 0.2, stroke_width: 0, stroke_color: '#FFFFFF' },
  },
  {
    slot: 5,
    name: 'SFX',
    patch: { size: 30, weight: 700, minimum_size: 8, color: '#111216', alignment: 'center', auto_fit: false },
    style: { italic: true, line_height: 1.0, letter_spacing: 0.6, stroke_width: 3.5, stroke_color: '#FFFFFF' },
  },
];

export function TypographyOverlay(props: {
  session: TypographySession;
  dialogues: Dialogue[];
  selected: string | null;
  visible: boolean;
  coverText?: boolean;
  overflowIds?: Set<string>;
  scale: number;
  offset: Point;
  width: number;
  height: number;
  imageWidth: number;
  imageHeight: number;
  enabled: boolean;
  showSelection: boolean;
  onSelect: (id: string) => void;
  onEdit: (id: string) => void;
  onGesture: (active: boolean) => void;
  onPointer: (point: Point) => void;
  onWheel: (event: WheelEvent) => void;
}) {
  const live = useSyncExternalStore(props.session.subscribe, props.session.getSnapshot);
  const [editor, setEditor] = useState<{ id: string; text: string } | null>(null);
  const editing = editor && editor.id === props.selected && props.dialogues.find(text => text.id === editor.id && !text.locked);
  const cancelled = useRef(false);
  const finish = (text: string) => {
    if (editor && editing && !cancelled.current && text !== editor.text) {
      props.session.edit(editor.id, { text });
      void props.session.flush().catch(() => {});
    }
    setEditor(null);
  };
  if (!props.visible) return null;
  const regions = props.dialogues
    .map(saved => live.drafts[saved.id] ?? saved)
    .filter(text => text.visible)
    .map(text => ({
      id: text.id,
      text: text.text,
      locked: text.locked,
      bubbleBound: Boolean(text.bubble_id),
      overflow: Boolean(
        props.overflowIds?.has(text.id) ||
          (text.bubble_id && props.overflowIds?.has(text.bubble_id)) ||
          (text.source_region_id && props.overflowIds?.has(text.source_region_id)),
      ),
      rect: [Math.floor(text.x), Math.floor(text.y), Math.ceil(text.width), Math.ceil(text.height)],
      livePreview: {
        family: text.family,
        size: text.size,
        weight: text.weight,
        italic: Boolean(text.style?.italic),
        color: text.color,
        alignment: text.alignment,
        lineHeight: text.style?.line_height ?? 1.18,
        strokeWidth: text.style?.stroke_width ?? 0,
        strokeColor: text.style?.stroke_color ?? '#ffffff',
        padding: text.padding ?? 8,
        rotation: text.style?.rotation ?? 0,
        autoFit: Boolean(text.auto_fit),
        useLiveFallback: Boolean(live.drafts[text.id] || live.loading[text.id]),
      },
    }));
  const editWidth = editing ? Math.min(props.width, Math.max(180, editing.width * props.scale)) : 0;
  const editHeight = editing ? Math.min(props.height, Math.max(72, Math.min(200, editing.height * props.scale))) : 0;
  return (
    <>
      <TextRegionOverlay
        typography
        regions={regions}
        images={live.layers}
        showCovers={props.coverText}
        selected={props.selected}
        scale={props.scale}
        offset={props.offset}
        width={props.width}
        height={props.height}
        imageWidth={props.imageWidth}
        imageHeight={props.imageHeight}
        enabled={props.enabled && !editing}
        showSelection={props.showSelection && !editing}
        controller={props.session.interaction}
        onSelect={props.onSelect}
        onEdit={text => {
          props.onEdit(text.id);
          cancelled.current = false;
          setEditor({ id: text.id, text: text.text });
        }}
        onCommit={(id, rect) => props.session.pose(id, rect)}
        onGesture={props.onGesture}
        onPointer={props.onPointer}
        onWheel={props.onWheel}
      />
      {editor && editing && (
        <textarea
          key={editor.id}
          className="canvas-dialogue-editor"
          aria-label="Edit dialogue on canvas"
          title="Ctrl+Enter to apply · Escape to cancel"
          autoFocus
          defaultValue={editor.text}
          maxLength={4000}
          style={{
            left: Math.max(0, Math.min(props.width - editWidth, props.offset.x + editing.x * props.scale)),
            top: Math.max(0, Math.min(props.height - editHeight, props.offset.y + editing.y * props.scale)),
            width: editWidth,
            height: editHeight,
          }}
          onBlur={event => finish(event.currentTarget.value)}
          onKeyDown={event => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === 'Escape' || (event.key === 'Enter' && (event.ctrlKey || event.metaKey))) {
              event.preventDefault();
              event.stopPropagation();
              cancelled.current = event.key === 'Escape';
              event.currentTarget.blur();
            }
          }}
        />
      )}
    </>
  );
}

const emptyDialogue: Dialogue = {
  id: '',
  text: '',
  bubble_id: null,
  source_region_id: null,
  x: 0,
  y: 0,
  width: 160,
  height: 80,
  family: 'Komika Text Kaps',
  size: 26,
  weight: 700,
  minimum_size: 8,
  color: '#111216',
  alignment: 'center',
  visible: true,
  auto_fit: true,
  padding: 2,
  style: { italic: false, line_height: 0.94, letter_spacing: -0.2, stroke_color: '#FFFFFF', stroke_width: 0 },
};

export function TypographyControls({
  api,
  session,
  selected,
  disabled: unavailable,
  bubbleHeader,
  canDraftEmptyBubble,
  draftAnchorKey,
  onEnsureDialogue,
  activeBadge = '—',
  onPrevBubble,
  onNextBubble,
  allDialogues = [],
  onSelectDialogue,
  overflowAlert,
  advancedOpen: controlledAdvancedOpen,
  onAdvancedOpenChange,
  activePresetSlot,
  onApplyPreset,
  layersNode,
  pageWidth,
  standardFontSize,
  maskGapRatio,
  onChangePageTypeset,
}: {
  api: Api | null;
  session: TypographySession;
  selected: Dialogue | null;
  disabled: boolean;
  onCreate?: () => void;
  onDelete?: (id: string) => void;
  sourceControls?: React.ReactNode;
  sourceOptions?: React.ReactNode;
  bubbleHeader?: React.ReactNode;
  onApprove?: () => void;
  approveDisabled?: boolean;
  boxBounds?: [number, number] | null;
  onExpandBox?: () => void;
  expandBusy?: boolean;
  canDraftEmptyBubble?: boolean;
  draftAnchorKey?: string | null;
  onEnsureDialogue?: (
    initialPatch: Partial<Dialogue>,
    consumeQueuedPatch?: () => Partial<Dialogue> | null,
  ) => Promise<Dialogue | null> | void;
  spotBrushControls?: ReactNode;
  activeBadge?: string;
  onPrevBubble?: () => void;
  onNextBubble?: () => void;
  allDialogues?: Dialogue[];
  onSelectDialogue?: (id: string) => void;
  overflowAlert?: { label: string; onJump: () => void } | null;
  advancedOpen?: boolean;
  onAdvancedOpenChange?: (next: boolean) => void;
  activePresetSlot?: number | null;
  onApplyPreset?: (slot: 1 | 2 | 3 | 4 | 5) => void;
  layersNode?: ReactNode;
  pageWidth?: number;
  standardFontSize?: number | null;
  maskGapRatio?: number | null;
  onChangePageTypeset?: (patch: { standard_font_size?: number | null; mask_gap_ratio?: number | null }) => void;
}) {
  const live = useSyncExternalStore(session.subscribe, session.getSnapshot, session.getSnapshot);
  const [fonts, setFonts] = useState<FontEntry[]>([]);
  const [fontError, setFontError] = useState('');
  const [tab, setTab] = useState<'style' | 'layers'>('style');
  const [internalAdvancedOpen, setInternalAdvancedOpen] = useState(false);
  const [internalPreset, setInternalPreset] = useState<number>(1);
  const defaultStdSize = pageWidth ? Math.max(14, Math.min(64, Math.round(pageWidth * 0.024))) : 24;
  const resolvedStdSize = standardFontSize ?? defaultStdSize;
  const resolvedGapRatio = maskGapRatio ?? 0.30;
  const [stdDraft, setStdDraft] = useState<number>(resolvedStdSize);
  const [gapDraft, setGapDraft] = useState<number>(resolvedGapRatio);
  const stdDraftRef = useRef<number>(resolvedStdSize);
  const gapDraftRef = useRef<number>(resolvedGapRatio);
  useEffect(() => {
    setStdDraft(resolvedStdSize);
    stdDraftRef.current = resolvedStdSize;
  }, [resolvedStdSize]);
  useEffect(() => {
    setGapDraft(resolvedGapRatio);
    gapDraftRef.current = resolvedGapRatio;
  }, [resolvedGapRatio]);
  const ensuringPromiseRef = useRef<Promise<Dialogue | null> | null>(null);
  const resolvedDialogueRef = useRef<Dialogue | null>(null);
  const queuedPatchRef = useRef<Partial<Dialogue> | null>(null);
  const anchorRef = useRef(draftAnchorKey);
  anchorRef.current = draftAnchorKey;

  const isAdvancedOpen = controlledAdvancedOpen !== undefined ? controlledAdvancedOpen : internalAdvancedOpen;
  const setAdvancedOpen = (next: boolean) => {
    if (onAdvancedOpenChange) onAdvancedOpenChange(next);
    else setInternalAdvancedOpen(next);
  };

  useEffect(() => {
    ensuringPromiseRef.current = null;
    resolvedDialogueRef.current = null;
    queuedPatchRef.current = null;
  }, [draftAnchorKey]);

  useEffect(() => {
    if (selected?.id) {
      ensuringPromiseRef.current = null;
      resolvedDialogueRef.current = null;
    }
  }, [selected?.id]);

  useEffect(() => {
    setFonts([]);
    setFontError('');
    if (!api) return;
    let stale = false;
    let version = 0;
    const load = () => {
      const request = ++version;
      setFonts([]);
      setFontError('');
      api
        .fontCatalog()
        .then(result => {
          if (!stale && request === version) {
            setFonts(result.fonts);
            setFontError('');
          }
        })
        .catch(error => {
          if (!stale && request === version) setFontError(error instanceof Error ? error.message : String(error));
        });
    };
    const unsubscribe = api.subscribeFontCatalog(load);
    load();
    return () => {
      stale = true;
      unsubscribe();
    };
  }, [api]);

  const catalogWithStandard = useMemo<FontEntry[]>(() => {
    const priorityOrder = [
      'Komika Text Kaps',
      'Komika Text Tight',
      'CCMeanwhile',
      'Architects Daughter',
      'Shadows Into Light',
      'Arial',
      'Segoe UI',
    ];
    if (fonts.length > 0) {
      return [...fonts].sort((a, b) => {
        const aAvail = a.status === 'Available' ? 0 : a.status === 'Fallback' ? 1 : 2;
        const bAvail = b.status === 'Available' ? 0 : b.status === 'Fallback' ? 1 : 2;
        if (aAvail !== bAvail) return aAvail - bAvail;
        const aIdx = priorityOrder.indexOf(a.family);
        const bIdx = priorityOrder.indexOf(b.family);
        const aRank = aIdx >= 0 ? aIdx : priorityOrder.length;
        const bRank = bIdx >= 0 ? bIdx : priorityOrder.length;
        if (aRank !== bRank) return aRank - bRank;
        return a.family.localeCompare(b.family);
      });
    }
    return [
      {
        family: 'Arial',
        weights: [400, 700],
        italicWeights: [400, 700],
        status: 'Available',
        sample: 'Sample Dialogue',
      },
    ];
  }, [fonts]);

  const selectedText = selected ? live.drafts[selected.id] ?? selected : null;
  const resolvedDraft = resolvedDialogueRef.current
    ? live.drafts[resolvedDialogueRef.current.id] ?? resolvedDialogueRef.current
    : null;
  const effectiveTarget = selectedText ?? resolvedDraft;
  const canDraftNew = Boolean(!selectedText && canDraftEmptyBubble && onEnsureDialogue && !unavailable);
  const text = effectiveTarget ?? emptyDialogue;
  const disabled = unavailable || (!selectedText && !canDraftNew) || Boolean(effectiveTarget?.locked);
  const style = text.style ?? {};
  const liveLayer = effectiveTarget ? live.layers[effectiveTarget.id] : undefined;
  const displayedSize = Math.round(text.auto_fit && liveLayer?.effectiveSize ? liveLayer.effectiveSize : text.size);

  const commit = () => {
    const commitTarget = selectedText ?? resolvedDraft;
    if (commitTarget) void session.flush().catch(() => {});
  };

  const applyWithAutoCreate = (patch: Partial<Dialogue>, immediate = false) => {
    const target = selectedText ?? (resolvedDialogueRef.current
      ? session.getSnapshot().drafts[resolvedDialogueRef.current.id] ?? resolvedDialogueRef.current
      : null);
    if (target) {
      session.edit(target.id, patch);
      if (immediate) void session.flush().catch(() => {});
      return;
    }
    if (!canDraftNew || !onEnsureDialogue) return;
    queuedPatchRef.current = { ...(queuedPatchRef.current ?? {}), ...patch };
    if (ensuringPromiseRef.current) return;
    const startAnchor = anchorRef.current;
    const initial = { text: ' ', ...queuedPatchRef.current };
    const createdPromise = Promise.resolve(
      onEnsureDialogue(initial, () => {
        const rest = queuedPatchRef.current;
        queuedPatchRef.current = null;
        return rest;
      }) ?? null,
    );
    ensuringPromiseRef.current = createdPromise;
    void createdPromise
      .then(created => {
        if (anchorRef.current !== startAnchor) return;
        if (created) {
          resolvedDialogueRef.current = created;
          const rest = queuedPatchRef.current;
          queuedPatchRef.current = null;
          if (rest) session.edit(created.id, rest);
          void session.flush().catch(() => {});
        } else {
          ensuringPromiseRef.current = null;
        }
      })
      .catch(() => {
        if (anchorRef.current === startAnchor) {
          ensuringPromiseRef.current = null;
          resolvedDialogueRef.current = null;
        }
      });
  };

  const change = (patch: Partial<Dialogue>, immediate = false) => applyWithAutoCreate(patch, immediate);

  const changeStyle = (patch: DialogueStyle, immediate = false) => {
    const base = effectiveTarget ? session.getSnapshot().drafts[text.id] ?? text : text;
    applyWithAutoCreate({ style: { ...base.style, ...patch } }, immediate);
  };

  const handlePresetClick = (slot: 1 | 2 | 3 | 4 | 5) => {
    setInternalPreset(slot);
    if (onApplyPreset) {
      onApplyPreset(slot);
      return;
    }
    const preset = TYPOGRAPHY_PRESETS.find(p => p.slot === slot);
    if (!preset) return;
    const base = effectiveTarget ? session.getSnapshot().drafts[text.id] ?? text : text;
    change({ ...preset.patch, style: { ...base.style, ...preset.style } }, true);
  };

  const currentFont = catalogWithStandard.find(font => font.family === text?.family);
  const supportsBold = Boolean((style.italic ? currentFont?.italicWeights : currentFont?.weights)?.some(w => w >= 600));
  const strokeWidthVal = Number(style.stroke_width ?? 0);
  const lineHeightVal = Number(style.line_height ?? 1.18);
  const trackingVal = Number(style.letter_spacing ?? 0);
  const haloEnabled = strokeWidthVal > 0;
  const shownPreset = activePresetSlot ?? internalPreset;

  return (
    <div
      className="typography-properties"
      data-typography-inspector="true"
      style={{ display: 'flex', flexDirection: 'column', gap: 12, height: '100%', minHeight: 0 }}
    >
      {/* Header: Typography + Mono #03 + ‹ › Stepper */}
      <div className="hf-inspector-head">
        <h2 className="hf-inspector-title">Typography</h2>
        <div style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
          <span
            style={{
              fontFamily: 'var(--font-mono)',
              fontSize: 11,
              fontWeight: 500,
              color: 'var(--text-secondary)',
              paddingRight: 4,
            }}
          >
            {activeBadge}
          </span>
          <button
            type="button"
            className="hf-icon-btn"
            style={{ width: 26, height: 26, minWidth: 26, minHeight: 26 }}
            disabled={!onPrevBubble}
            onClick={onPrevBubble}
            aria-label="Previous bubble"
            title="Previous bubble (Shift+Tab)"
          >
            <ChevronLeft size={14} strokeWidth={1.5} />
          </button>
          <button
            type="button"
            className="hf-icon-btn"
            style={{ width: 26, height: 26, minWidth: 26, minHeight: 26 }}
            disabled={!onNextBubble}
            onClick={onNextBubble}
            aria-label="Next bubble"
            title="Next bubble (Tab)"
          >
            <ChevronRight size={14} strokeWidth={1.5} />
          </button>
        </div>
      </div>

      {/* Compact Box Tools (Sort RTL / Reorder / Merge / Split / + / Del) */}
      {bubbleHeader}

      {/* Neutral Style | Layers Tabs (32px) */}
      <HfSegmented<'style' | 'layers'>
        value={tab}
        ariaLabel="Typography inspector view"
        options={[
          { value: 'style', label: 'Style' },
          { value: 'layers', label: `Layers${allDialogues.length ? ` (${allDialogues.length})` : ''}` },
        ]}
        onChange={setTab}
      />

      {tab === 'style' ? (
        <>
          {fontError && (
            <p role="alert" className="warning-note m-0" style={{ fontSize: 11 }}>
              {fontError}
            </p>
          )}

          {/* Core 6 Style Controls (Fixed position — 0px shift when Advanced opens!) */}
          <div
            key={selectedText?.id ?? (canDraftNew ? 'drafting-bubble' : 'no-dialogue')}
            className="hf-inspector-section"
            aria-disabled={disabled}
          >
            {/* 1. Font */}
            <div className="hf-font-field">
              <FontBrowser
                fonts={catalogWithStandard}
                value={text.family}
                disabled={disabled}
                onSelect={family => change({ family }, true)}
              />
            </div>

            {/* 2. Presets 1–5 (Alt+1..5) */}
            <div className="hf-preset-bar" role="group" aria-label="Typography presets">
              {TYPOGRAPHY_PRESETS.map(p => (
                <button
                  key={p.slot}
                  type="button"
                  disabled={disabled}
                  className={`hf-preset-btn ${shownPreset === p.slot ? 'is-active' : ''}`}
                  title={`Preset ${p.slot}: ${p.name} (Alt+${p.slot})`}
                  aria-pressed={shownPreset === p.slot}
                  onClick={() => handlePresetClick(p.slot)}
                >
                  {p.slot}
                </button>
              ))}
            </div>

            {/* 3. Size Scrubber (32px, neutral) */}
            <HfScrubber
              label="Size"
              value={displayedSize}
              min={8}
              max={120}
              step={1}
              unit="px"
              disabled={disabled}
              onChange={val => change(manualFontSizePatch(text, val))}
              onCommit={commit}
            />

            {/* 4. Leading Scrubber (32px, neutral) */}
            <HfScrubber
              label="Leading"
              value={lineHeightVal}
              min={0.85}
              max={2.0}
              step={0.02}
              formatValue={v => v.toFixed(2)}
              disabled={disabled}
              onChange={val => changeStyle({ line_height: val })}
              onCommit={commit}
            />

            {/* 5. Alignment (3-segment neutral) */}
            <HfSegmented<'left' | 'center' | 'right'>
              value={text.alignment}
              ariaLabel="Text alignment"
              disabled={disabled}
              options={[
                { value: 'left', label: <AlignLeft size={15} strokeWidth={1.5} aria-hidden="true" />, title: 'Align left' },
                { value: 'center', label: <AlignCenter size={15} strokeWidth={1.5} aria-hidden="true" />, title: 'Align center' },
                { value: 'right', label: <AlignRight size={15} strokeWidth={1.5} aria-hidden="true" />, title: 'Align right' },
              ]}
              onChange={alignment => change({ alignment }, true)}
            />

            {/* 6. Auto-Fit inside bubble (Neutral toggle ON/OFF) */}
            <HfToggle
              label="Auto-Fit inside bubble"
              checked={Boolean(text.auto_fit)}
              disabled={disabled}
              onChange={checked => {
                if (!checked) {
                  change({ auto_fit: false }, true);
                  return;
                }
                const targetSize = Math.max(text.size, 26);
                const autoRotate =
                  Math.round(style.rotation ?? 0) === 0 &&
                  shouldAutoRotateVerticalStrip(text.width, text.height, text.text);
                change(
                  {
                    auto_fit: true,
                    size: targetSize,
                    minimum_size: Math.min(text.minimum_size, 8),
                    ...(autoRotate ? { style: { ...style, rotation: 90 } } : {}),
                  },
                  true,
                );
              }}
            />

            {onChangePageTypeset && (
              <>
                <HfScrubber
                  label={`Standar (${pageWidth ? ((stdDraft / pageWidth) * 100).toFixed(1) : '2.4'}% W)`}
                  value={stdDraft}
                  min={10}
                  max={72}
                  step={1}
                  unit="px"
                  disabled={unavailable}
                  onChange={val => {
                    const rounded = Math.round(val);
                    setStdDraft(rounded);
                    stdDraftRef.current = rounded;
                  }}
                  onCommit={() => {
                    if (stdDraftRef.current !== resolvedStdSize) {
                      onChangePageTypeset({ standard_font_size: stdDraftRef.current });
                    }
                  }}
                />
                <HfScrubber
                  label="Gap mask"
                  value={gapDraft}
                  min={0.10}
                  max={0.60}
                  step={0.02}
                  formatValue={v => `${v.toFixed(2)}×`}
                  disabled={unavailable}
                  onChange={val => {
                    const rounded = Math.round(val * 100) / 100;
                    setGapDraft(rounded);
                    gapDraftRef.current = rounded;
                  }}
                  onCommit={() => {
                    if (Math.abs(gapDraftRef.current - resolvedGapRatio) > 0.001) {
                      onChangePageTypeset({ mask_gap_ratio: gapDraftRef.current });
                    }
                  }}
                />
              </>
            )}
          </div>

          {/* Inline Downward Advanced Card (03 closed ↔ 03b open, NO X, NO shadow) */}
          <div className="hf-inspector-scroll">
            <HfDisclosureCard
              title="Advanced"
              icon={<SlidersHorizontal size={15} strokeWidth={1.5} />}
              open={isAdvancedOpen}
              onToggle={() => setAdvancedOpen(!isAdvancedOpen)}
            >
              <span className="hf-group-caption">Teks</span>
              <HfColorSwatch
                label="Text color"
                value={text.color}
                disabled={disabled}
                onChange={hex => change({ color: hex })}
                onCommit={commit}
              />

              <div className="hf-style-inline-pair">
                <span className="hf-section-label">Gaya huruf</span>
                <div className="hf-style-inline-btns" role="group" aria-label="Text emphasis">
                  <button
                    type="button"
                    aria-label="Bold text"
                    aria-pressed={text.weight >= 600}
                    disabled={disabled || (!supportsBold && text.weight < 600)}
                    title={supportsBold ? 'Bold' : 'Bold not available for this font'}
                    className={`hf-mini-toggle-btn ${text.weight >= 600 ? 'is-active' : ''}`}
                    onClick={() => change({ weight: text.weight >= 600 ? 400 : 700 }, true)}
                  >
                    <Bold size={13} strokeWidth={2} aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    aria-label="Italic text"
                    aria-pressed={Boolean(style.italic)}
                    disabled={disabled}
                    title="Italic"
                    className={`hf-mini-toggle-btn ${style.italic ? 'is-active' : ''}`}
                    onClick={() => changeStyle({ italic: !style.italic }, true)}
                  >
                    <Italic size={13} strokeWidth={2} aria-hidden="true" />
                  </button>
                </div>
              </div>

              <HfScrubber
                label="Tracking"
                value={trackingVal}
                min={-2}
                max={8}
                step={0.2}
                formatValue={v => `${v > 0 ? '+' : ''}${v.toFixed(1)} px`}
                disabled={disabled}
                onChange={val => changeStyle({ letter_spacing: val })}
                onCommit={commit}
              />

              <HfToggle
                label="Teks vertikal (Tategaki)"
                checked={Boolean(style.vertical_text)}
                disabled={disabled}
                onChange={checked =>
                  changeStyle(
                    checked ? { vertical_text: true, rotation: 0 } : { vertical_text: false },
                    true,
                  )
                }
              />

              <div className="hf-style-inline-pair">
                <span className="hf-section-label">Rotasi</span>
                <div className="hf-style-inline-btns" role="group" aria-label="Text rotation presets">
                  {([
                    { deg: 0, label: '0°', title: 'Horizontal (0°)' },
                    { deg: -90, label: '-90°', title: 'Vertikal ke atas (-90°)' },
                    { deg: 90, label: '+90°', title: 'Vertikal ke bawah (+90°)' },
                  ] as const).map(opt => {
                    const currentRot = Math.round(style.rotation ?? 0);
                    return (
                      <button
                        key={opt.deg}
                        type="button"
                        aria-label={opt.title}
                        aria-pressed={currentRot === opt.deg}
                        disabled={disabled}
                        title={opt.title}
                        className={`hf-mini-toggle-btn ${currentRot === opt.deg ? 'is-active' : ''}`}
                        style={{ minWidth: 34, padding: '0 6px', fontSize: 11 }}
                        onClick={() => changeStyle({ rotation: opt.deg }, true)}
                      >
                        {opt.label}
                      </button>
                    );
                  })}
                </div>
              </div>

              <HfScrubber
                label="Angle"
                value={Math.round(style.rotation ?? 0)}
                min={-180}
                max={180}
                step={1}
                unit="°"
                disabled={disabled}
                onChange={val => changeStyle({ rotation: val })}
                onCommit={commit}
              />

              <span className="hf-group-caption" style={{ marginTop: 4 }}>Outline &amp; Halo</span>
              <HfScrubber
                label="Stroke width"
                value={strokeWidthVal}
                min={0}
                max={8}
                step={0.5}
                formatValue={v => `${v.toFixed(1)} px`}
                disabled={disabled}
                onChange={val => changeStyle({ stroke_width: val })}
                onCommit={commit}
              />

              <HfColorSwatch
                label="Stroke color"
                value={style.stroke_color ?? '#FFFFFF'}
                disabled={disabled}
                onChange={hex => changeStyle({ stroke_color: hex })}
                onCommit={commit}
              />

              <HfToggleSwatch
                label="Halo"
                value={style.stroke_color ?? '#FFFFFF'}
                checked={haloEnabled}
                disabled={disabled}
                onColorChange={hex => changeStyle({ stroke_color: hex })}
                onColorCommit={commit}
                onToggle={next => changeStyle({ stroke_width: next ? Math.max(2.5, strokeWidthVal || 2.5) : 0 }, true)}
              />
            </HfDisclosureCard>

            {live.errors[text.id] && (
              <p role="alert" className="warning-note m-0" style={{ fontSize: 11 }}>
                {live.errors[text.id]}
              </p>
            )}
          </div>
        </>
      ) : (
        <div className="hf-inspector-scroll">
          {layersNode ? (
            layersNode
          ) : allDialogues.length > 0 ? (
            <TypographyLayerList
              session={session}
              dialogues={allDialogues}
              selected={selected?.id ?? null}
              disabled={unavailable}
              onSelect={id => onSelectDialogue?.(id)}
            />
          ) : (
            <div style={{ padding: '20px 8px', textAlign: 'center', fontSize: 12, color: 'var(--text-muted)' }}>
              No text layers on this page yet.
            </div>
          )}
        </div>
      )}

      {/* Pinned Overflow Row at bottom of Inspector (Always visible when overflow exists) */}
      {overflowAlert && (
        <div className="hf-overflow-pinned" role="status">
          <span className="hf-overflow-pinned-left">
            <AlertTriangle size={15} strokeWidth={1.75} style={{ flex: 'none' }} aria-hidden="true" />
            <span className="truncate">{overflowAlert.label} overflow</span>
          </span>
          <button type="button" className="hf-overflow-jump" onClick={overflowAlert.onJump}>
            Lompat ke {overflowAlert.label}
          </button>
        </div>
      )}
    </div>
  );
}

export function TypographyLayerList({
  session,
  dialogues,
  selected,
  onSelect,
  onLayer,
  disabled,
}: {
  session: TypographySession;
  dialogues: Dialogue[];
  selected: string | null;
  onSelect: (id: string) => void;
  onLayer?: (id: string, patch: LayerPatch) => void;
  disabled?: boolean;
}) {
  const live = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const ordered = onLayer ? [...dialogues].reverse() : dialogues;
  return (
    <div className="typography-layer-list">
      {ordered.map((saved, row) => {
        const text = live.drafts[saved.id] ?? saved;
        const index = onLayer ? dialogues.length - 1 - row : row;
        const label = `#${String(index + 1).padStart(2, '0')}`;
        return (
          <div key={text.id} className={selected === text.id ? 'selected' : ''}>
            <input
              type="checkbox"
              aria-label={`${label} export visibility`}
              checked={text.visible}
              disabled={disabled || (!onLayer && text.locked)}
              onChange={event => {
                const visible = event.target.checked;
                if (onLayer) onLayer(text.id, { visible });
                else {
                  session.edit(text.id, { visible });
                  void session.flush().catch(() => {});
                }
              }}
            />
            <button type="button" onClick={() => onSelect(text.id)}>
              {label} · {text.text || 'Empty layer'}
            </button>
            {onLayer && (
              <div className="layer-order-actions">
                <button
                  type="button"
                  aria-label={`${text.locked ? 'Unlock' : 'Lock'} ${label}`}
                  aria-pressed={Boolean(text.locked)}
                  disabled={disabled}
                  onClick={() => onLayer(text.id, { locked: !text.locked })}
                >
                  {text.locked ? 'Unlock' : 'Lock'}
                </button>
                <button
                  type="button"
                  aria-label={`Bring ${label} forward`}
                  disabled={disabled || text.locked || row === 0}
                  onClick={() => onLayer(text.id, { move: 'up' })}
                >
                  ↑
                </button>
                <button
                  type="button"
                  aria-label={`Send ${label} backward`}
                  disabled={disabled || text.locked || row === ordered.length - 1}
                  onClick={() => onLayer(text.id, { move: 'down' })}
                >
                  ↓
                </button>
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}

export function TypographyExportNotice({ session, count }: { session: TypographySession; count: number }) {
  const live = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const warnings = Object.values(live.layers).flatMap(layer => layer.warnings);
  const errors = Object.values(live.errors);
  return (
    <div className="typography-export-notice">
      <p>{count} editable text layer(s). Export bakes visible typography onto the cleaned image.</p>
      {[...new Set([...warnings, ...errors])].map((warning, index) => (
        <p className="warning-note" key={index}>
          {warning}
        </p>
      ))}
    </div>
  );
}

export function TypographyCardControls({
  session,
  dialogues,
  bubbleId,
  selected,
  disabled,
  onTarget,
}: {
  session: TypographySession;
  dialogues: Dialogue[];
  bubbleId: string;
  selected: string | null;
  disabled: boolean;
  onTarget: (id: string) => void;
}) {
  const getCardSnapshot = useMemo(() => {
    let previous: { text: Dialogue | null; layer: TypographyRender | undefined; pending: boolean; error: string | undefined } | undefined;
    return () => {
      const live = session.getSnapshot();
      const text = cardDialogue(
        dialogues.map(item => live.drafts[item.id] ?? item),
        bubbleId,
        selected,
      );
      const layer = text ? live.layers[text.id] : undefined;
      const pending = Boolean(text && (live.loading[text.id] || live.drafts[text.id]));
      const error = text ? live.errors[text.id] : undefined;
      if (previous && previous.text === text && previous.layer === layer && previous.pending === pending && previous.error === error) {
        return previous;
      }
      previous = { text, layer, pending, error };
      return previous;
    };
  }, [session, dialogues, bubbleId, selected]);
  const { text, layer, pending, error } = useSyncExternalStore(session.subscribe, getCardSnapshot);
  const unavailable = disabled || !text || !text.visible;
  const reason = !text
    ? 'Select a linked dialogue first.'
    : !text.visible
      ? 'This dialogue is hidden.'
      : `Dialogue ${String(dialogues.findIndex(item => item.id === text.id) + 1).padStart(2, '0')} · ${text.text.slice(0, 40) || 'empty text'}`;
  const change = (delta: number) => {
    if (unavailable || !text) return;
    onTarget(text.id);
    void session.resizeFont(text.id, bubbleId, delta).catch(() => {});
  };
  return (
    <div className="bubble-style-footer" title={reason} data-card-dialogue={text?.id}>
      <button type="button" disabled={unavailable || text!.size <= 8} aria-label={`Decrease font size for candidate ${bubbleId}`} onClick={() => change(-1)}>
        −
      </button>
      <span aria-live="polite">{text ? `${text.size} px${text.auto_fit ? ` · Fit ${pending || !layer ? '…' : layer.effectiveSize + ' px'}` : ''}` : '— px'}</span>
      <button type="button" disabled={unavailable || text!.size >= 144} aria-label={`Increase font size for candidate ${bubbleId}`} onClick={() => change(1)}>
        +
      </button>
      {text && error && <span role="alert">Preview failed</span>}
    </div>
  );
}
