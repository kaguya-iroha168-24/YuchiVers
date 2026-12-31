import { bubbleAt, selectionLayer } from '../ui/selection';
import { useQolCanvas } from '../ui/qolContext';
import { memo, useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import { Stage, Layer, Image as CanvasImage, Rect, Line, Group, Circle } from 'react-konva';
import type Konva from 'konva';
import { TextRegionOverlay } from './TextRegionOverlay';
import { TypographyOverlay } from './Typography';
import type { TypographySession } from '../ui/typography';
import type { RegionInteraction, RegionRect } from '../ui/regionEditing';
import { ChevronsLeftRight, Maximize, ZoomIn, ZoomOut } from 'lucide-react';
import type { Bubble, DetectionMode, TextRegion, Dialogue, TypographyDebugOverlay } from '../api';
import { ViewportController, fitScale, imageOffset, roundedImageRect, toImage, visibleImageRect, zoomAt, type Point, type ViewMode } from '../ui/viewport';
import { getCanvasTheme } from '../ui/canvasTheme';

function useSize(ref: React.RefObject<HTMLDivElement | null>) {
  const [size, setSize] = useState({ width: 1, height: 1 });
  useEffect(() => { if (!ref.current) return; const observer = new ResizeObserver(([entry]) => setSize({ width: Math.max(1, entry.contentRect.width), height: Math.max(1, entry.contentRect.height) })); observer.observe(ref.current); return () => observer.disconnect(); }, [ref]);
  return size;
}

export type PcdStage = 'original' | 'mask' | 'cleaned' | 'final';

export function computeCurtainMetrics(
  split: number,
  imageWidth: number,
  imageHeight: number,
  offset: Point,
  scale: number,
  viewport: { width: number; height: number },
) {
  const clampedSplit = Math.max(0, Math.min(1, split));
  const imgLeft = offset.x;
  const imgTop = offset.y;
  const imgWidth = Math.max(1, imageWidth * scale);
  const imgHeight = Math.max(1, imageHeight * scale);
  const imgRight = imgLeft + imgWidth;
  const imgBottom = imgTop + imgHeight;
  const visLeft = Math.max(0, Math.min(viewport.width, imgLeft));
  const visRight = Math.max(0, Math.min(viewport.width, imgRight));
  const visTop = Math.max(0, Math.min(viewport.height, imgTop));
  const visBottom = Math.max(0, Math.min(viewport.height, imgBottom));
  const visHeight = Math.max(0, visBottom - visTop);
  const cut = imageWidth * clampedSplit;
  const dividerX = imgLeft + cut * scale;
  return {
    split: clampedSplit,
    cut,
    imgLeft,
    imgTop,
    imgWidth,
    imgHeight,
    imgRight,
    imgBottom,
    visLeft,
    visRight,
    visTop,
    visBottom,
    visHeight,
    dividerX,
    showDivider: visHeight > 0 && dividerX >= -24 && dividerX <= viewport.width + 24,
    showLeftLabel: visHeight >= 48 && dividerX - visLeft >= 74,
    showRightLabel: visHeight >= 48 && visRight - dividerX >= 74,
  };
}

export function curtainSplitFromClientX(
  clientX: number,
  hostLeft: number,
  imgLeft: number,
  imgWidth: number,
  viewportWidth: number,
): number {
  const minX = Math.max(0, imgLeft);
  const maxX = Math.min(viewportWidth, imgLeft + imgWidth);
  const localX = Math.max(minX, Math.min(maxX, clientX - hostLeft));
  return Math.max(0, Math.min(1, (localX - imgLeft) / Math.max(1, imgWidth)));
}

export function FloatingCanvasToolbar({
  controller,
  pcdStage = 'final',
  onPcdStage,
  showDebugOverlay = false,
  onToggleDebugOverlay,
}: {
  controller: ViewportController;
  boxOps?: ReactNode;
  pcdStage?: PcdStage;
  onPcdStage?: (stage: PcdStage) => void;
  showDebugOverlay?: boolean;
  onToggleDebugOverlay?: () => void;
}) {
  const view = useSyncExternalStore(controller.subscribe, controller.getSnapshot, controller.getSnapshot);
  const { scale } = useSyncExternalStore(controller.subscribeMetrics, controller.getMetrics, controller.getMetrics);
  const viewModes: Array<{ id: ViewMode; label: string; title: string }> = [
    { id: 'dual', label: 'Split', title: 'Synced Dual-Canvas Split View' },
    { id: 'onion', label: 'Curtain', title: 'Curtain Wipe Compare View' },
    { id: 'single', label: 'Focus', title: 'Single Focus Canvas View' },
  ];
  const stages: Array<{ id: PcdStage; label: string; title: string }> = [
    { id: 'original', label: 'Raw', title: 'Stage 1: Raw Input Image' },
    { id: 'mask', label: 'Mask', title: 'Stage 2: CV Segmentation & Inpainting Mask' },
    { id: 'cleaned', label: 'Clean', title: 'Stage 3: Inpainted Background Only' },
    { id: 'final', label: 'Final', title: 'Stage 4: Final Translation Overlay' },
  ];

  return (
    <aside
      className="yw-bottom-bar"
      role="toolbar"
      aria-label="Kontrol tampilan kanvas dan zoom"
      onPointerDown={event => event.stopPropagation()}
    >
      <div className="yw-bottom-bar-left">
        <div className="yw-bar-group" role="group" aria-label="Mode tampilan kanvas">
          {viewModes.map(m => (
            <button
              key={m.id}
              type="button"
              className={`yw-bar-btn ${view.mode === m.id ? 'is-active' : ''}`}
              title={m.title}
              aria-pressed={view.mode === m.id}
              onClick={() => controller.update({ mode: m.id, peek: false })}
            >
              {m.label}
            </button>
          ))}
        </div>

        {onPcdStage && (
          <>
            <div className="yw-bar-sep" aria-hidden="true" />
            <div className="yw-bar-group" role="group" aria-label="Lapisan kanvas">
              {stages.map(s => (
                <button
                  key={s.id}
                  type="button"
                  className={`yw-bar-btn ${pcdStage === s.id ? 'is-active' : ''}`}
                  title={s.title}
                  aria-pressed={pcdStage === s.id}
                  onClick={() => onPcdStage(s.id)}
                >
                  {s.label}
                </button>
              ))}
            </div>
          </>
        )}

        {onToggleDebugOverlay && (
          <>
            <div className="yw-bar-sep" aria-hidden="true" />
            <div className="yw-bar-group" role="group" aria-label="Debug overlay">
              <button
                type="button"
                className={`yw-bar-btn ${showDebugOverlay ? 'is-active' : ''}`}
                title="Tampilkan Debug Overlay (body_mask cyan, safe_mask hijau/merah, kategori & rasio)"
                aria-pressed={showDebugOverlay}
                onClick={onToggleDebugOverlay}
              >
                Debug
              </button>
            </div>
          </>
        )}
      </div>

      <div className="yw-bottom-bar-right">
        <div className="yw-bar-group" role="group" aria-label="Kontrol zoom">
          <button type="button" className="yw-bar-btn is-zoom-step" title="Perkecil (−)" aria-label="Perkecil zoom" onClick={() => controller.zoomBy(1 / 1.2)}>−</button>
          <button type="button" className="yw-bar-btn is-zoom-readout" title="Reset zoom ke 100%" onClick={() => controller.actualScale(1.0)}>{Math.round(scale * 100)}%</button>
          <button type="button" className="yw-bar-btn is-zoom-step" title="Perbesar (+)" aria-label="Perbesar zoom" onClick={() => controller.zoomBy(1.2)}>+</button>
          <button type="button" className="yw-bar-btn" title="Sesuaikan halaman (Fit)" aria-label="Fit halaman" onClick={() => controller.fit('page')}>Fit</button>
        </div>
      </div>
    </aside>
  );
}

export function ViewportModeControls({ controller, disabled }: { controller: ViewportController; disabled: boolean }) {
  const view = useSyncExternalStore(controller.subscribe, controller.getSnapshot);
  return <span className="view-mode-controls" aria-label="View Modes">{(['single', 'dual', 'onion'] as ViewMode[]).map(mode => <button key={mode} disabled={disabled} className={view.mode === mode ? 'active' : ''} aria-pressed={view.mode === mode} title={mode === 'single' ? 'Focus Canvas' : mode === 'dual' ? 'Split Dual Viewport' : 'Curtain Wipe Comparison'} onClick={() => controller.update({ mode, peek: false })}>{mode === 'onion' ? 'Curtain' : mode === 'single' ? 'Focus' : 'Split'}</button>)}</span>;
}

export function ViewportReadout({ controller }: { controller: ViewportController }) {
  const metrics = useSyncExternalStore(controller.subscribeMetrics, controller.getMetrics);
  const pointer = useSyncExternalStore(controller.subscribePointer, controller.getPointer);
  return <><span>{Math.round(metrics.scale * 100)}%</span><span className="coordinate-status">{pointer ? `X: ${Math.round(pointer.point.x)} Y: ${Math.round(pointer.point.y)}` : 'X: — Y: —'}</span></>;
}

export function ViewportZoomControls({ controller }: { controller: ViewportController }) {
  const { scale } = useSyncExternalStore(controller.subscribeMetrics, controller.getMetrics);
  return <div className="canvas-controls" aria-label="Canvas zoom">
    <button id="canvas-zoom-out" className="chrome-button" title="Zoom out" aria-label="Zoom out" onClick={() => controller.zoomBy(1 / 1.2)}><ZoomOut size={15} /></button>
    <label className="zoom-value"><input aria-label="Canvas zoom percent" type="number" min="1" max="1200" value={Math.round(scale * 100)} onChange={event => { const value = Number(event.target.value); if (value >= 1 && value <= 1200) controller.actualScale(value / 100); }} />%</label>
    <button className="chrome-button" title="Zoom in" aria-label="Zoom in" onClick={() => controller.zoomBy(1.2)}><ZoomIn size={15} /></button>
    <button aria-label="Fit Page" title="Fit Page" onClick={() => controller.fit('page')}><Maximize size={14} /></button>
    <button onClick={() => controller.fit('width')}>Fit Width</button>
    <button onClick={() => controller.fit('actual')}>100%</button>
  </div>;
}

function Ruler({ axis, length, scale, offset, limit, controller }: { axis: 'x' | 'y'; length: number; scale: number; offset: number; limit: number; controller: ViewportController }) {
  const pointer = useSyncExternalStore(controller.subscribePointer, controller.getPointer);
  const step = [10, 25, 50, 100, 250, 500, 1000, 2500].find(value => value * scale >= 45) ?? 5000;
  const first = Math.max(0, Math.ceil(-offset / scale / step) * step);
  const ticks: number[] = [];
  for (let value = first; value <= Math.min(limit, (length - offset) / scale); value += step) ticks.push(value);
  const position = pointer ? pointer.point[axis] * scale + offset : -1;
  return <svg className={`image-ruler ruler-${axis}`} width={axis === 'x' ? length : 20} height={axis === 'y' ? length : 20} aria-label={`${axis.toUpperCase()} ruler in native image pixels`}>
    {ticks.map(value => { const at = value * scale + offset; return <g key={value}>{axis === 'x' ? <><line x1={at} x2={at} y1={12} y2={20} /><text x={at + 3} y={9}>{value}</text></> : <><line x1={12} x2={20} y1={at} y2={at} /><text x={3} y={at - 3} transform={`rotate(-90 3 ${at - 3})`}>{value}</text></>}</g>; })}
    {position >= 0 && position <= length && (axis === 'x' ? <line className="ruler-pointer" x1={position} x2={position} y1={0} y2={20} /> : <line className="ruler-pointer" x1={0} x2={20} y1={position} y2={position} />)}
  </svg>;
}

export type CanvasTool = 'select' | 'pan' | 'manual' | 'text' | 'mask-add' | 'mask-erase' | 'heal-brush' | 'heal-touchup' | 'heal-pure' | 'heal-restore';
export type HealingStroke = { points: Point[]; radius: number; mode: 'add' | 'erase' };

type LayerOpacity = {
  typeset: number;
  mask: number;
  working: number;
  original: number;
};

type PaneProps = {
  activeLayer: 'bubble' | 'source' | 'dialogue' | null;
  title: string; showDims?: boolean; source: 'original' | 'editing'; image: HTMLImageElement | null; comparison: HTMLImageElement | null; mask: HTMLImageElement | null; containers: HTMLImageElement | null;
  width: number; height: number; scale: number; controller: ViewportController; bubbles: Bubble[]; textRegions: TextRegion[]; selected: Set<string>; selectedTextId: string | null;
  tool: CanvasTool; brushRadius: number; showRulers: boolean; showBoxes: boolean; showMask: boolean; maskOnly?: boolean; onion: boolean;
  healingStrokes?: HealingStroke[]; healBrushMode?: 'add' | 'erase';
  layerOpacity?: LayerOpacity; eyedropperActive?: boolean; pureColor?: [number, number, number];
  detectionMode: DetectionMode; interaction: RegionInteraction; editable: boolean; showRegions: boolean; showSelection: boolean;
  bubbleStatuses?: Record<string, 'raw' | 'draft' | 'done' | 'error' | 'excluded'>;
  onCommitBubble: (id: string, rect: RegionRect) => Promise<void>; onDeselect: () => void; onEditText: (region: TextRegion) => void; onCommitRegion: (id: string, rect: RegionRect) => Promise<void>; onGesture: (active: boolean) => void;
  onBubble: (id: string, multi: boolean) => void; onText: (id: string) => void; onRect: (rect: [number, number, number, number]) => void; onBrush?: (points: Point[]) => void; onEscape: () => void;
  onBrushRadiusChange?: (radius: number) => void; onSampleColor?: (rgb: [number, number, number]) => void;
  onPaintActiveChange?: (active: boolean) => void;
  typography: { session: TypographySession; dialogues: Dialogue[]; selected: string | null; visible: boolean; coverText?: boolean; onSelect: (id: string) => void; onEdit: (id: string) => void };
  debugOverlay?: TypographyDebugOverlay | null;
  showDebugOverlay?: boolean;
};

function samplePixelFromImage(img: HTMLImageElement | null, x: number, y: number): [number, number, number] | null {
  if (!img) return null;
  const canvas = document.createElement('canvas');
  canvas.width = 1;
  canvas.height = 1;
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;
  ctx.drawImage(img, Math.floor(x), Math.floor(y), 1, 1, 0, 0, 1, 1);
  const data = ctx.getImageData(0, 0, 1, 1).data;
  return [data[0], data[1], data[2]];
}

const CanvasPane = memo(function CanvasPane(props: PaneProps) {
  const host = useRef<HTMLDivElement>(null);
  const size = useSize(host);
  const stage = useRef<Konva.Stage>(null);
  const view = useSyncExternalStore(props.controller.subscribe, props.controller.getSnapshot);
  const qol = useQolCanvas();
  const drag = useRef<{ point: Point; pan: Point } | null>(null);
  const rightDrag = useRef<{ pointer: number; point: Point; pan: Point } | null>(null);
  const selectionStart = useRef<Point | null>(null);
  const brushPoints = useRef<Point[]>([]);
  const brushFlatPoints = useRef<number[]>([]);
  const brushDraftLine = useRef<Konva.Line>(null);
  const brushCursor = useRef<Konva.Circle>(null);
  const mirrorCursor = useRef<Konva.Group>(null);
  const [draft, setDraft] = useState<[number, number, number, number] | null>(null);
  const [painting, setPainting] = useState(false);
  const scale = props.scale;
  const canvasTheme = getCanvasTheme();
  const maskMode = props.tool.startsWith('mask-') || props.tool.startsWith('heal-');
  const touchUpMode = props.tool === 'heal-touchup';
  const brushEnabled = maskMode && props.onBrush && props.editable && !view.peek;
  const restoreMirrorEnabled = props.source === 'original' && props.tool === 'heal-restore' && view.mode === 'dual' && !props.maskOnly;
  useEffect(() => {
    const syncMirror = () => {
      const node = mirrorCursor.current;
      if (!node) return;
      if (!restoreMirrorEnabled) {
        if (node.visible()) {
          node.visible(false);
          node.getLayer()?.batchDraw();
        }
        return;
      }
      const p = props.controller.getPointer();
      if (p && p.source === 'editing') {
        node.position(p.point);
        node.visible(true);
      } else {
        node.visible(false);
      }
      node.getLayer()?.batchDraw();
    };
    syncMirror();
    if (!restoreMirrorEnabled) return;
    return props.controller.subscribePointer(syncMirror);
  }, [props.controller, restoreMirrorEnabled]);
  const textMode = props.detectionMode === 'text';
  const showTextBoxes = textMode && props.showBoxes && (props.source === 'original' || view.mode !== 'dual');
  const selectedBubble = [...props.selected][0] ?? null;
  const layer = selectionLayer({ editing: props.source === 'editing', mask: maskMode, dialogue: props.activeLayer === 'dialogue' ? props.typography.selected : null, text: props.activeLayer === 'source' ? props.selectedTextId : null, bubble: props.activeLayer === 'bubble' ? selectedBubble : null });
  const offset = imageOffset(size, props, view.pan, scale);
  const native = (): Point | null => { const point = stage.current?.getPointerPosition(); return point ? toImage(point, offset, scale, props.width, props.height) : null; };
  const resetGesture = () => {
    const wasPainting = brushPoints.current.length > 0;
    drag.current = null;
    if (host.current) delete host.current.dataset.panning;
    selectionStart.current = null;
    brushPoints.current = [];
    brushFlatPoints.current = [];
    const line = brushDraftLine.current;
    if (line) {
      line.visible(false);
      line.points([]);
      line.getLayer()?.batchDraw();
    }
    setDraft(null);
    setPainting(false);
    if (wasPainting) props.onPaintActiveChange?.(false);
  };
  const release = (pointerId: number) => { const content = stage.current?.getContent(); if (content?.hasPointerCapture(pointerId)) content.releasePointerCapture(pointerId); };
  const panTo = (start: { point: Point; pan: Point }, event: PointerEvent) => {
    props.controller.scheduleUpdate({ pan: { x: start.pan.x - (event.clientX - start.point.x) / scale, y: start.pan.y - (event.clientY - start.point.y) / scale } });
  };
  const stopRightDrag = (event: React.PointerEvent<HTMLDivElement>) => {
    if (rightDrag.current?.pointer !== event.pointerId) return;
    event.stopPropagation();
    rightDrag.current = null;
    delete event.currentTarget.dataset.rightPanning;
    delete event.currentTarget.dataset.panning;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
  };
  const raw = view.peek && props.source === 'editing' ? props.comparison : props.image;
  const curtain = computeCurtainMetrics(view.split, props.width, props.height, offset, scale, size);
  const cut = curtain.cut;
  return (
    <section className="canvas-pane">
      {!props.onion && (
        <div className="pane-caption hf-pane-caption">
          <span>{view.peek && props.source === 'editing' ? 'Original · Quick Peek' : props.title}</span>
          {(props.showDims ?? true) && <span className="hf-pane-dims">{props.width} × {props.height}</span>}
        </div>
      )}
      <div className={props.showRulers ? 'ruler-grid' : 'ruler-grid rulers-hidden'}>
        {props.showRulers && (
          <>
            <div className="ruler-origin">px</div>
            <Ruler axis="x" length={size.width} scale={scale} offset={offset.x} limit={props.width} controller={props.controller} />
            <Ruler axis="y" length={size.height} scale={scale} offset={offset.y} limit={props.height} controller={props.controller} />
          </>
        )}
        <div
          className="stage-host"
          ref={host}
          tabIndex={0}
          data-viewport="true"
          aria-label={`${props.title} canvas. Right-drag to pan. Escape leaves canvas.`}
          onPointerDownCapture={event => {
            if (event.button !== 2 || drag.current || selectionStart.current || brushPoints.current.length) return;
            event.preventDefault();
            event.stopPropagation();
            event.currentTarget.setPointerCapture(event.pointerId);
            rightDrag.current = { pointer: event.pointerId, point: { x: event.clientX, y: event.clientY }, pan: props.controller.getSnapshot().pan };
            event.currentTarget.dataset.rightPanning = 'true';
            event.currentTarget.dataset.panning = 'true';
          }}
          onPointerMoveCapture={event => {
            const start = rightDrag.current;
            if (start?.pointer !== event.pointerId) return;
            if ((event.buttons & 2) === 0) { stopRightDrag(event); return; }
            event.stopPropagation();
            panTo(start, event.nativeEvent);
          }}
          onPointerUpCapture={stopRightDrag}
          onPointerCancelCapture={stopRightDrag}
          onLostPointerCapture={event => { if (event.target === event.currentTarget) stopRightDrag(event); }}
          onContextMenu={event => event.preventDefault()}
          onKeyDown={event => { if (event.key === 'Escape') { props.controller.update({ peek: false }); props.onEscape(); } }}
          onBlur={() => { if (props.controller.getSnapshot().peek) props.controller.update({ peek: false }); }}
        >
          <Stage
            ref={stage}
            width={size.width}
            height={size.height}
            scaleX={scale}
            scaleY={scale}
            x={offset.x}
            y={offset.y}
            onWheel={event => {
              event.evt.preventDefault();
              if (event.evt.altKey && brushEnabled && props.onBrushRadiusChange) {
                const step = Math.max(1, Math.round(props.brushRadius * 0.15));
                const nextRadius = Math.max(1, Math.min(120, props.brushRadius + (event.evt.deltaY < 0 ? step : -step)));
                props.onBrushRadiusChange(nextRadius);
                return;
              }
              const point = stage.current?.getPointerPosition() ?? { x: size.width / 2, y: size.height / 2 };
              props.controller.scheduleUpdate(zoomAt(view, event.evt.deltaY < 0 ? 1.11 : 0.9, point, size, props, scale));
            }}
            onPointerDown={event => {
              if (event.evt.button !== 0 && event.evt.button !== 1) return;
              host.current?.focus({ preventScroll: true });
              stage.current?.getContent().setPointerCapture(event.evt.pointerId);
              const point = native(); if (!point) return;
              props.controller.updatePointer({ point, source: props.source });
              if ((props.eyedropperActive || (event.evt.altKey && props.tool === 'heal-pure')) && event.evt.button === 0 && props.onSampleColor) {
                const sampled = samplePixelFromImage(props.image, point.x, point.y);
                if (sampled) props.onSampleColor(sampled);
                return;
              }
              if (brushEnabled && event.evt.button === 0) {
                brushPoints.current = [point];
                brushFlatPoints.current = [point.x, point.y, point.x + 0.01, point.y + 0.01];
                setPainting(true);
                props.onPaintActiveChange?.(true);
                const line = brushDraftLine.current;
                if (line) {
                  line.points(brushFlatPoints.current);
                  line.visible(true);
                  line.getLayer()?.batchDraw();
                }
                return;
              }
              if (qol?.reorderMode && event.target === event.target.getStage()) {
                const screen = stage.current?.getPointerPosition();
                if (screen) {
                  const pt = { x: (screen.x - offset.x) / scale, y: (screen.y - offset.y) / scale };
                  const hit = textMode ? bubbleAt(props.textRegions, pt) : bubbleAt(props.bubbles, pt);
                  if (hit) qol.onReorderClick(hit.id);
                }
              } else if (props.tool === 'select' && props.editable && event.target === event.target.getStage() && event.evt.shiftKey) {
                const screen = stage.current?.getPointerPosition();
                const hit = !textMode && screen && bubbleAt(props.bubbles, { x: (screen.x - offset.x) / scale, y: (screen.y - offset.y) / scale });
                if (hit) props.onBubble(hit.id, true);
                else {
                  drag.current = { point: { x: event.evt.clientX, y: event.evt.clientY }, pan: view.pan };
                  if (host.current) host.current.dataset.panning = 'true';
                }
              } else if (props.tool === 'pan' || event.evt.button === 1 || (event.evt.shiftKey && props.tool !== 'manual' && props.tool !== 'text')) {
                drag.current = { point: { x: event.evt.clientX, y: event.evt.clientY }, pan: view.pan };
                if (host.current) host.current.dataset.panning = 'true';
              } else if (props.tool === 'select' && props.editable && event.target === event.target.getStage()) {
                const screen = stage.current?.getPointerPosition();
                const pt = screen ? { x: (screen.x - offset.x) / scale, y: (screen.y - offset.y) / scale } : null;
                const hitBubble = !textMode && pt ? bubbleAt(props.bubbles, pt) : null;
                const hitRegion = textMode && pt ? bubbleAt(props.textRegions, pt) : null;
                if (hitBubble) props.onBubble(hitBubble.id, Boolean(event.evt.ctrlKey || event.evt.metaKey || event.evt.shiftKey));
                else if (hitRegion) props.onText(hitRegion.id);
                else props.onDeselect();
              } else if (props.tool === 'manual' || props.tool === 'text') {
                selectionStart.current = point;
                setDraft([point.x, point.y, 0, 0]);
              }
            }}
            onPointerMove={event => {
              if (drag.current) {
                panTo(drag.current, event.evt);
                return;
              }
              const point = native();
              if (point) {
                props.controller.schedulePointer({ point, source: props.source });
                brushCursor.current?.position(point);
              }
              brushCursor.current?.visible(Boolean(point));
              if (brushPoints.current.length && point) {
                if (brushPoints.current.length < 2000) {
                  const last = brushPoints.current[brushPoints.current.length - 1];
                  const dx = point.x - last.x;
                  const dy = point.y - last.y;
                  if (dx * dx + dy * dy >= 2.25) {
                    brushPoints.current.push(point);
                    brushFlatPoints.current.push(point.x, point.y);
                    const line = brushDraftLine.current;
                    if (line) {
                      line.points(brushFlatPoints.current);
                      line.visible(true);
                      line.getLayer()?.batchDraw();
                    }
                  }
                }
              } else if (selectionStart.current && point) {
                setDraft([
                  Math.min(point.x, selectionStart.current.x),
                  Math.min(point.y, selectionStart.current.y),
                  Math.abs(point.x - selectionStart.current.x),
                  Math.abs(point.y - selectionStart.current.y),
                ]);
              }
            }}
            onPointerUp={event => {
              const points = brushPoints.current;
              const rect = draft ? roundedImageRect(draft, props.width, props.height) : null;
              resetGesture();
              if (points.length) props.onBrush?.(points);
              if (rect && rect[2] >= 8 && rect[3] >= 8) props.onRect(rect);
              release(event.evt.pointerId);
            }}
            onPointerCancel={event => { resetGesture(); release(event.evt.pointerId); }}
            onPointerLeave={() => {
              brushCursor.current?.hide();
              if (props.controller.getPointer()?.source === props.source) {
                props.controller.updatePointer(null);
              }
            }}
            onLostPointerCapture={resetGesture}
          >
            <Layer listening={false}>
              {props.maskOnly ? (
                <>
                  <Rect x={0} y={0} width={props.width} height={props.height} fill={canvasTheme.bgCanvas} />
                  {props.mask && <CanvasImage image={props.mask} width={props.width} height={props.height} opacity={1} />}
                </>
              ) : (
                <>
                  {props.source === 'editing' && props.comparison && !props.onion && !view.peek && (props.layerOpacity?.working ?? 100) < 100 && (
                    <CanvasImage image={props.comparison} width={props.width} height={props.height} opacity={(props.layerOpacity?.original ?? 100) / 100} />
                  )}
                  {props.onion && !view.peek ? (
                    <>
                      {props.comparison && <CanvasImage image={props.comparison} width={props.width} height={props.height} opacity={(props.layerOpacity?.original ?? 100) / 100} />}
                      <Group clipX={cut} clipY={0} clipWidth={props.width - cut} clipHeight={props.height}>
                        {props.image && <CanvasImage image={props.image} width={props.width} height={props.height} opacity={(props.layerOpacity?.working ?? 100) / 100} />}
                      </Group>
                    </>
                  ) : (
                    raw && <CanvasImage image={raw} width={props.width} height={props.height} opacity={(props.source === 'original' || view.peek ? (props.layerOpacity?.original ?? 100) : (props.layerOpacity?.working ?? 100)) / 100} />
                  )}
                </>
              )}

              {!props.maskOnly && props.showMask && props.mask && (
                <CanvasImage image={props.mask} width={props.width} height={props.height} opacity={(props.layerOpacity?.mask ?? 100) / 100} />
              )}
            </Layer>

            {!props.maskOnly && props.healingStrokes && props.healingStrokes.length > 0 && (
              <Layer listening={false} opacity={0.48}>
                {props.healingStrokes.map((st, idx) =>
                  st.points.length <= 1 && st.points[0] ? (
                    <Circle
                      key={idx}
                      x={st.points[0].x}
                      y={st.points[0].y}
                      radius={st.radius}
                      fill={st.mode === 'erase' ? '#000000' : canvasTheme.brushAdd}
                      globalCompositeOperation={st.mode === 'erase' ? 'destination-out' : 'source-over'}
                    />
                  ) : (
                    <Line
                      key={idx}
                      points={st.points.flatMap(point => [point.x, point.y])}
                      stroke={st.mode === 'erase' ? '#000000' : canvasTheme.brushAdd}
                      strokeWidth={st.radius * 2}
                      lineCap="round"
                      lineJoin="round"
                      globalCompositeOperation={st.mode === 'erase' ? 'destination-out' : 'source-over'}
                    />
                  )
                )}
              </Layer>
            )}

            {brushEnabled && (
              <Layer listening={false}>
                <Line
                  ref={brushDraftLine}
                  visible={false}
                  points={[]}
                  stroke={
                    touchUpMode
                      ? canvasTheme.brushAdd
                      : props.tool === 'mask-erase' || (props.tool === 'heal-brush' && props.healBrushMode === 'erase')
                        ? canvasTheme.brushErase
                        : props.tool === 'heal-restore'
                          ? canvasTheme.brushRestore
                          : props.tool === 'heal-pure' && props.pureColor
                            ? `rgb(${props.pureColor[0]},${props.pureColor[1]},${props.pureColor[2]})`
                            : canvasTheme.brushAdd
                  }
                  strokeWidth={props.brushRadius * 2}
                  lineCap="round"
                  lineJoin="round"
                  opacity={touchUpMode ? 0.16 : props.tool === 'heal-pure' ? 0.95 : 0.48}
                />
                <Circle
                  ref={brushCursor}
                  visible={false}
                  radius={props.brushRadius}
                  fill={touchUpMode ? 'transparent' : canvasTheme.accentSelection}
                  stroke={
                    touchUpMode
                      ? canvasTheme.brushAdd
                      : props.tool === 'heal-brush' && props.healBrushMode === 'erase'
                        ? canvasTheme.brushErase
                        : props.tool === 'heal-restore'
                          ? canvasTheme.brushRestore
                          : canvasTheme.brushAdd
                  }
                  strokeWidth={(touchUpMode ? 1.25 : 1.5) / scale}
                  dash={touchUpMode ? [4 / scale, 3 / scale] : undefined}
                />
              </Layer>
            )}

            {restoreMirrorEnabled && (
              <Layer listening={false}>
                <Group ref={mirrorCursor} visible={false} listening={false}>
                  <Circle
                    radius={props.brushRadius}
                    fill="rgba(52, 211, 153, 0.08)"
                    stroke={canvasTheme.brushRestore}
                    strokeWidth={1.6 / scale}
                    dash={[5 / scale, 3 / scale]}
                  />
                  <Line
                    points={[-4 / scale, 0, 4 / scale, 0]}
                    stroke={canvasTheme.brushRestore}
                    strokeWidth={1.25 / scale}
                  />
                  <Line
                    points={[0, -4 / scale, 0, 4 / scale]}
                    stroke={canvasTheme.brushRestore}
                    strokeWidth={1.25 / scale}
                  />
                </Group>
              </Layer>
            )}

            {draft && (
              <Layer listening={false}>
                <Rect
                  x={draft[0]}
                  y={draft[1]}
                  width={draft[2]}
                  height={draft[3]}
                  stroke={canvasTheme.selectionStroke}
                  strokeWidth={1.5 / scale}
                  dash={[6 / scale, 4 / scale]}
                  fill={canvasTheme.selectionFill}
                />
              </Layer>
            )}
          </Stage>

          {!props.maskOnly && !textMode && (props.showBoxes || props.selected.size > 0 || qol?.reorderMode || props.bubbles.some(b => b.manualRegion && !b.hasAppliedMask && b.cleaning !== 'Cleaned')) && !maskMode && (props.source === 'original' || view.mode !== 'dual' || layer === 'bubble' || qol?.reorderMode || props.bubbles.some(b => b.manualRegion && !b.hasAppliedMask && b.cleaning !== 'Cleaned')) && (
            <div style={props.onion ? { position: 'absolute', inset: 0, clipPath: `inset(0 ${Math.max(0, size.width - curtain.dividerX)}px 0 0)`, pointerEvents: 'none' } : undefined}>
              <TextRegionOverlay
                showHighlight={props.showSelection}
                selectionOnly={Boolean(qol?.reorderMode) || props.source === 'original'}
                candidate
                regions={props.bubbles
                  .filter(b =>
                    (props.showBoxes && (props.source === 'original' || view.mode !== 'dual' || qol?.reorderMode))
                    || props.selected.has(b.id)
                    || Boolean(b.manualRegion && !b.hasAppliedMask && b.cleaning !== 'Cleaned')
                  )
                  .map(b => ({
                    id: b.id,
                    rect: b.rect as RegionRect,
                    text: '',
                    number: props.bubbles.indexOf(b) + 1,
                    shape: b.shape,
                    cornerRadius: b.cornerRadius,
                    status: props.bubbleStatuses?.[b.id] ?? (b.excluded ? 'excluded' : 'raw'),
                    overflow: props.source !== 'original' && Boolean(qol?.overflowIds?.has(b.id)),
                    isManual: Boolean(b.manualRegion),
                    isCleaned: Boolean(b.hasAppliedMask || b.cleaning === 'Cleaned'),
                  }))}
                reviewIds={new Set(props.bubbles.filter(b => b.confidence != null && b.confidence < 0.25).map(b => b.id))}
                selected={[...props.selected][0] ?? null}
                selectedIds={props.selected}
                reorderMode={Boolean(qol?.reorderMode)}
                reorderOrder={qol?.reorderOrder}
                onReorderClick={qol?.onReorderClick}
                scale={scale}
                offset={offset}
                width={size.width}
                height={size.height}
                imageWidth={props.width}
                imageHeight={props.height}
                enabled={props.editable && props.tool === 'select'}
                showSelection={props.showSelection && layer === 'bubble'}
                controller={props.interaction}
                onSelect={id => props.onBubble(id, false)}
                onMultiSelect={props.onBubble}
                onEdit={() => {}}
                onCommit={props.onCommitBubble}
                onGesture={props.onGesture}
                onPointer={point => props.controller.schedulePointer({ point, source: props.source })}
                onWheel={event => {
                  event.preventDefault();
                  const bounds = host.current?.getBoundingClientRect();
                  if (bounds) props.controller.scheduleUpdate(zoomAt(view, event.deltaY < 0 ? 1.11 : 0.9, { x: event.clientX - bounds.left, y: event.clientY - bounds.top }, size, props, scale));
                }}
              />
            </div>
          )}

          {!props.maskOnly && props.showRegions && !maskMode && (showTextBoxes || (textMode && qol?.reorderMode) || (!qol?.reorderMode && props.source === 'editing' && (props.activeLayer === 'source' || (textMode && props.textRegions.some(r => r.origin === 'manual' && !props.bubbles.find(b => b.id === r.bubbleId)?.hasAppliedMask))))) && (
            <TextRegionOverlay
              numberedText={showTextBoxes || (textMode && Boolean(qol?.reorderMode))}
              selectionOnly={Boolean(qol?.reorderMode) || props.source === 'original'}
              showHighlight={props.showSelection && props.activeLayer === 'source'}
              regions={(showTextBoxes || (textMode && qol?.reorderMode)
                ? props.textRegions.filter(region => region.origin === 'automatic_text_detection' || region.origin === 'manual' || region.id === props.selectedTextId || Boolean(qol?.selectedTextIds?.has(region.id)))
                : props.textRegions.filter(region => region.id === props.selectedTextId || Boolean(qol?.selectedTextIds?.has(region.id)) || (textMode && region.origin === 'manual' && !props.bubbles.find(b => b.id === region.bubbleId)?.hasAppliedMask))
              ).map(region => {
                const linkedBubble = region.bubbleId ? props.bubbles.find(b => b.id === region.bubbleId) : undefined;
                const isManual = region.origin === 'manual' || Boolean(linkedBubble?.manualRegion);
                const isCleaned = Boolean(linkedBubble?.hasAppliedMask || linkedBubble?.cleaning === 'Cleaned');
                return { ...region, number: qol?.readingOrderMap?.[region.id], overflow: false, isManual, isCleaned };
              })}
              selected={props.selectedTextId}
              selectedIds={qol?.selectedTextIds}
              onMultiSelect={qol?.onTextMultiSelect}
              reorderMode={Boolean(qol?.reorderMode)}
              reorderOrder={qol?.reorderOrder}
              onReorderClick={qol?.onReorderClick}
              scale={scale}
              offset={offset}
              width={size.width}
              height={size.height}
              imageWidth={props.width}
              imageHeight={props.height}
              enabled={props.editable && props.tool === 'select'}
              showSelection={props.showSelection && layer === 'source'}
              controller={props.interaction}
              onSelect={props.onText}
              onEdit={region => {
                const text = props.textRegions.find(item => item.id === region.id);
                if (text) props.onEditText(text);
              }}
              onCommit={props.onCommitRegion}
              onGesture={props.onGesture}
              onPointer={point => props.controller.updatePointer({ point, source: props.source })}
              onWheel={event => {
                event.preventDefault();
                const bounds = host.current?.getBoundingClientRect();
                if (bounds) props.controller.update(zoomAt(view, event.deltaY < 0 ? 1.11 : 0.9, { x: event.clientX - bounds.left, y: event.clientY - bounds.top }, size, props, scale));
              }}
            />
          )}

          {!props.maskOnly && props.source === 'editing' && props.typography.visible && !view.peek && (
            <div
              className="typography-overlay-clip"
              style={{
                opacity: painting ? 0.1 : (props.layerOpacity?.typeset ?? 100) / 100,
                transition: 'opacity 140ms ease',
                clipPath: props.onion ? `inset(0 0 0 ${Math.max(0, curtain.dividerX)}px)` : undefined,
                pointerEvents: qol?.reorderMode || painting || touchUpMode ? 'none' : undefined,
              }}
            >
              <TypographyOverlay
                {...props.typography}
                overflowIds={qol?.overflowIds}
                scale={scale}
                offset={offset}
                width={size.width}
                height={size.height}
                imageWidth={props.width}
                imageHeight={props.height}
                enabled={props.editable && props.tool === 'select' && !qol?.reorderMode}
                showSelection={props.showSelection && layer === 'dialogue'}
                onGesture={props.onGesture}
                onPointer={point => props.controller.schedulePointer({ point, source: props.source })}
                onWheel={event => {
                  event.preventDefault();
                  const bounds = host.current?.getBoundingClientRect();
                  if (bounds) props.controller.scheduleUpdate(zoomAt(view, event.deltaY < 0 ? 1.11 : 0.9, { x: event.clientX - bounds.left, y: event.clientY - bounds.top }, size, props, scale));
                }}
              />
            </div>
          )}

          {props.source === 'editing' && props.showDebugOverlay && props.debugOverlay && !view.peek && (
            <div
              className="typography-overlay-clip"
              aria-label="Typeset Debug Mask Overlay"
              style={{ pointerEvents: 'none', zIndex: 8 }}
            >
              <img
                src={`data:image/png;base64,${props.debugOverlay.png}`}
                alt=""
                draggable={false}
                style={{
                  position: 'absolute',
                  left: offset.x,
                  top: offset.y,
                  width: props.debugOverlay.width * scale,
                  height: props.debugOverlay.height * scale,
                  maxWidth: 'none',
                  maxHeight: 'none',
                  pointerEvents: 'none',
                  userSelect: 'none',
                }}
              />
              {props.debugOverlay.items.map(item => {
                const modeLabel = item.mode === 'mask'
                  ? (item.maskSource === 'screentone_contour' ? 'TONE' : 'MASK')
                  : 'BOX';
                const gapRounded = Number(Number(item.gapPx ?? 0).toFixed(1));
                const isPreviewOnly = item.category === 'preview';
                const statusLabel = item.pixelCheckPassed && !item.overflow ? 'OK' : 'OVF';
                const catTag = item.category && item.category !== 'normal' && !isPreviewOnly ? ` · ${item.category}` : '';
                const ratioTag = item.ratio !== null ? ` · r${item.ratio.toFixed(1)}` : '';
                const compactLabel = isPreviewOnly
                  ? `${modeLabel} · g${gapRounded}`
                  : `${modeLabel} ${Math.round(item.effectiveSize)}px · g${gapRounded}${catTag}${ratioTag} · ${statusLabel}`;
                const fullDetail = isPreviewOnly
                  ? `${modeLabel} (belum diterjemahkan) · safe gap ${gapRounded}px`
                  : `${modeLabel} · font ${Math.round(item.effectiveSize)}px · gap ${gapRounded}px · ${item.category} · ratio ${item.ratio !== null ? item.ratio.toFixed(2) : '—'} · ${statusLabel}`;
                return (
                <div
                  key={item.id}
                  title={fullDetail}
                  style={{
                    position: 'absolute',
                    left: offset.x + item.rect[0] * scale,
                    top: Math.max(4, offset.y + item.rect[1] * scale - 18),
                    background: item.overflow ? 'rgba(180, 28, 28, 0.92)' : 'rgba(14, 20, 30, 0.88)',
                    color: item.overflow ? '#FFE4E4' : isPreviewOnly ? '#A5F3FC' : '#7BF2FF',
                    border: `1px solid ${item.overflow ? '#FF5A5F' : isPreviewOnly ? 'rgba(56, 189, 248, 0.58)' : 'rgba(0, 212, 255, 0.72)'}`,
                    borderRadius: 4,
                    padding: '1px 5px',
                    fontSize: 10,
                    lineHeight: '14px',
                    fontFamily: 'var(--font-mono, monospace)',
                    whiteSpace: 'nowrap',
                    pointerEvents: 'none',
                    boxShadow: '0 1px 4px rgba(0, 0, 0, 0.45)',
                  }}
                >
                  {compactLabel}
                </div>
                );
              })}
            </div>
          )}

          {/* Curtain Wipe Sharp Divider + Neutral Circular Handle + Panel-Bounded Labels */}
          {props.onion && (
            <>
              {curtain.showDivider && (
                <div
                  className="onion-divider hf-curtain-divider"
                  role="slider"
                  aria-label="Drag curtain comparison divider"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={Math.round(curtain.split * 100)}
                  tabIndex={0}
                  style={{
                    left: `${curtain.dividerX}px`,
                    top: `${curtain.visTop}px`,
                    height: `${curtain.visHeight}px`,
                    bottom: 'auto',
                  }}
                  onPointerDown={event => { event.stopPropagation(); event.currentTarget.setPointerCapture(event.pointerId); }}
                  onPointerMove={event => {
                    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
                      const bounds = host.current?.getBoundingClientRect();
                      if (bounds) {
                        const nextSplit = curtainSplitFromClientX(
                          event.clientX,
                          bounds.left,
                          curtain.imgLeft,
                          curtain.imgWidth,
                          size.width,
                        );
                        props.controller.scheduleUpdate({ split: nextSplit });
                      }
                    }
                  }}
                  onPointerUp={event => event.currentTarget.releasePointerCapture(event.pointerId)}
                  onKeyDown={event => {
                    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
                      event.preventDefault();
                      props.controller.update({ split: Math.max(0, Math.min(1, view.split + (event.key === 'ArrowRight' ? 0.02 : -0.02))) });
                    }
                  }}
                >
                  <span className="hf-curtain-handle" aria-hidden="true">
                    <ChevronsLeftRight size={16} strokeWidth={1.5} />
                  </span>
                </div>
              )}
              {curtain.showLeftLabel && (
                <span
                  className="hf-curtain-corner-label is-left"
                  style={{
                    top: `${curtain.visTop + 10}px`,
                    left: `${curtain.visLeft + 10}px`,
                    bottom: 'auto',
                  }}
                >
                  Original
                </span>
              )}
              {curtain.showRightLabel && (
                <span
                  className="hf-curtain-corner-label is-right"
                  style={{
                    top: `${curtain.visTop + 10}px`,
                    left: `${curtain.visRight - 10}px`,
                    right: 'auto',
                    bottom: 'auto',
                    transform: 'translateX(-100%)',
                  }}
                >
                  Cleaned
                </span>
              )}
            </>
          )}
        </div>
      </div>
    </section>
  );
});

export function CanvasWorkspace(props: {
  activeLayer: PaneProps['activeLayer']; controller: ViewportController; original: HTMLImageElement | null; working: HTMLImageElement | null; containers: HTMLImageElement | null; mask: HTMLImageElement | null;
  width: number; height: number; name: string; bubbles: Bubble[]; textRegions: TextRegion[]; selected: Set<string>; selectedTextId: string | null; tool: PaneProps['tool']; brushRadius: number; showRulers: boolean; showBoxes: boolean; showMask: boolean; showOriginal: boolean; showWorking: boolean;
  pcdStage?: PcdStage; onPcdStage?: (stage: PcdStage) => void;
  healingStrokes?: HealingStroke[]; healBrushMode?: 'add' | 'erase';
  layerOpacity?: LayerOpacity; eyedropperActive?: boolean; pureColor?: [number, number, number];
  bubbleStatuses?: Record<string, 'raw' | 'draft' | 'done' | 'error' | 'excluded'>;
  onCommitBubble: PaneProps['onCommitBubble']; onDeselect: () => void; detectionMode: DetectionMode; interaction: RegionInteraction; editable: boolean; showRegions: boolean; showSelection: boolean; onEditText: PaneProps['onEditText']; onCommitRegion: PaneProps['onCommitRegion']; onGesture: PaneProps['onGesture'];
  onBubble: PaneProps['onBubble']; onText: PaneProps['onText']; onRect: PaneProps['onRect']; onBrush: NonNullable<PaneProps['onBrush']>;
  onBrushRadiusChange?: (radius: number) => void; onSampleColor?: (rgb: [number, number, number]) => void;
  onPaintActiveChange?: (active: boolean) => void;
  verticalToolDock?: ReactNode;
  onCanvasHud?: ReactNode;
  typography: PaneProps['typography'];
  debugOverlay?: TypographyDebugOverlay | null;
  showDebugOverlay?: boolean;
  onToggleDebugOverlay?: () => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  const size = useSize(host);
  const view = useSyncExternalStore(props.controller.subscribe, props.controller.getSnapshot);
  const qol = useQolCanvas();
  const activeStage: PcdStage = props.pcdStage ?? 'final';
  const rulerSize = props.showRulers ? 20 : 0;
  const captionOffset = view.mode === 'onion' ? 0 : 30;
  const area = {
    width: Math.max(1, (view.mode === 'dual' ? (size.width - 1) / 2 : size.width) - rulerSize),
    height: Math.max(1, size.height - captionOffset - rulerSize),
  };
  const scale = fitScale(area, props, view.fit, view.zoom);
  useEffect(() => { props.controller.updateMetrics({ ...area, imageWidth: props.width, imageHeight: props.height, scale }); }, [area.width, area.height, props.controller, props.width, props.height, scale]);
  useEffect(() => { const cancel = () => { if (props.controller.getSnapshot().peek) props.controller.update({ peek: false }); }; window.addEventListener('blur', cancel); return () => window.removeEventListener('blur', cancel); }, [props.controller]);

  const common = {
    detectionMode: props.detectionMode,
    activeLayer: props.activeLayer,
    onCommitBubble: props.onCommitBubble,
    onDeselect: props.onDeselect,
    typography: props.typography,
    interaction: props.interaction,
    editable: props.editable,
    showRegions: props.showRegions,
    showSelection: props.showSelection,
    onEditText: props.onEditText,
    onCommitRegion: props.onCommitRegion,
    onGesture: props.onGesture,
    controller: props.controller,
    width: props.width,
    height: props.height,
    scale,
    bubbles: props.bubbles,
    textRegions: props.textRegions,
    selected: props.selected,
    selectedTextId: props.selectedTextId,
    tool: props.tool,
    brushRadius: props.brushRadius,
    healingStrokes: props.healingStrokes,
    healBrushMode: props.healBrushMode,
    showRulers: props.showRulers,
    showBoxes: props.showBoxes,
    containers: props.containers,
    bubbleStatuses: props.bubbleStatuses,
    layerOpacity: props.layerOpacity,
    eyedropperActive: props.eyedropperActive,
    pureColor: props.pureColor,
    onBrushRadiusChange: props.onBrushRadiusChange,
    onSampleColor: props.onSampleColor,
    onPaintActiveChange: props.onPaintActiveChange,
    onBubble: props.onBubble,
    onText: props.onText,
    onRect: props.onRect,
    onEscape: () => document.getElementById('canvas-zoom-out')?.focus(),
  };

  const rightTitle =
    activeStage === 'original'
      ? 'Original'
      : activeStage === 'mask'
        ? 'Detection Mask'
        : activeStage === 'cleaned'
          ? 'Cleaned · Inpainted'
          : 'Translated · Live Typeset';
  const rightImage =
    activeStage === 'original'
      ? (props.showOriginal ? props.original : null)
      : activeStage === 'mask'
        ? null
        : (props.showWorking ? props.working : null);
  const rightComparison = activeStage === 'mask' ? null : (props.showOriginal ? props.original : null);
  const rightTypography = activeStage === 'final' ? props.typography : { ...props.typography, visible: false };

  return (
    <div className="yw-canvas-shell">
      <div className={`dual-canvas viewport-panes mode-${view.mode}`} ref={host} role="region" aria-label={`Page canvas: ${props.name}`}>
        {props.verticalToolDock}

        {view.mode === 'dual' && (
          <CanvasPane
            {...common}
            title="Original"
            showDims={true}
            source="original"
            image={props.showOriginal ? props.original : null}
            comparison={null}
            mask={null}
            showMask={false}
            onion={false}
            onBrush={props.tool.startsWith('heal-') && props.tool !== 'heal-restore' ? props.onBrush : undefined}
          />
        )}

        <CanvasPane
          {...common}
          title={rightTitle}
          showDims={view.mode !== 'dual'}
          source="editing"
          image={rightImage}
          comparison={rightComparison}
          mask={props.mask}
          maskOnly={activeStage === 'mask'}
          showMask={activeStage === 'mask' ? true : props.showMask}
          typography={rightTypography}
          debugOverlay={props.debugOverlay}
          showDebugOverlay={props.showDebugOverlay}
          onion={view.mode === 'onion'}
          onBrush={props.onBrush}
        />

        {qol?.reorderMode && (
          <div className="reorder-hud-banner" role="status" aria-live="polite">
            <span>Reorder Mode: Click bubbles in reading order</span>
            <span className="reorder-hud-next">(Next: #{String(qol.reorderNextNumber).padStart(2, '0')})</span>
            <span>· Press Esc or Enter to finish</span>
            <button type="button" className="reorder-hud-done" onClick={qol.onFinishReorder}>Finish</button>
          </div>
        )}

        {props.onCanvasHud}
      </div>

      <FloatingCanvasToolbar
        controller={props.controller}
        boxOps={qol?.boxOpsNode}
        pcdStage={activeStage}
        onPcdStage={props.onPcdStage}
        showDebugOverlay={props.showDebugOverlay}
        onToggleDebugOverlay={props.onToggleDebugOverlay}
      />
    </div>
  );
}

export function MiniMap({ controller, image }: { controller: ViewportController; image: HTMLImageElement | null }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const view = useSyncExternalStore(controller.subscribe, controller.getSnapshot);
  const metrics = useSyncExternalStore(controller.subscribeMetrics, controller.getMetrics);
  const width = 180, height = 92;
  const ratio = image ? Math.min(width / image.width, height / image.height) : 1;
  const imageWidth = image ? image.width * ratio : 0, imageHeight = image ? image.height * ratio : 0;
  const offset = { x: (width - imageWidth) / 2, y: (height - imageHeight) / 2 };
  useEffect(() => { const target = canvas.current; if (!target) return; const dpr = window.devicePixelRatio || 1; target.width = width * dpr; target.height = height * dpr; const context = target.getContext('2d'); if (!context) return; context.scale(dpr, dpr); context.clearRect(0, 0, width, height); if (!image) return; context.drawImage(image, offset.x, offset.y, imageWidth, imageHeight); const [x, y, w, h] = visibleImageRect(metrics, view.pan); context.strokeStyle = getCanvasTheme().minimapViewport; context.lineWidth = 1.5; context.strokeRect(offset.x + x * ratio, offset.y + y * ratio, w * ratio, h * ratio); }, [image, imageWidth, imageHeight, metrics, offset.x, offset.y, ratio, view.pan]);
  const navigate = (event: React.PointerEvent<HTMLCanvasElement>) => { if (!image) return; const bounds = event.currentTarget.getBoundingClientRect(); const x = (event.clientX - bounds.left) * width / bounds.width, y = (event.clientY - bounds.top) * height / bounds.height; controller.update({ pan: { x: Math.max(0, Math.min(image.width, (x - offset.x) / ratio)) - image.width / 2, y: Math.max(0, Math.min(image.height, (y - offset.y) / ratio)) - image.height / 2 } }); };
  return <div className="mini-map"><div className="section-label">Mini-map</div><canvas ref={canvas} style={{ width, height }} aria-label="Mini-map: click or drag to pan the image" tabIndex={image ? 0 : -1} onPointerDown={event => { event.currentTarget.setPointerCapture(event.pointerId); navigate(event); }} onPointerMove={event => { if (event.currentTarget.hasPointerCapture(event.pointerId)) navigate(event); }} onPointerUp={event => event.currentTarget.releasePointerCapture(event.pointerId)} onKeyDown={event => { const directions: Record<string, Point> = { ArrowLeft: { x: -30, y: 0 }, ArrowRight: { x: 30, y: 0 }, ArrowUp: { x: 0, y: -30 }, ArrowDown: { x: 0, y: 30 } }; const delta = directions[event.key]; if (delta && image) { event.preventDefault(); controller.update({ pan: { x: view.pan.x + delta.x, y: view.pan.y + delta.y } }); } }} />{!image && <span>No source image</span>}</div>;
}

export function LoupePreview({ controller, original, working }: { controller: ViewportController; original: HTMLImageElement | null; working: HTMLImageElement | null }) {
  const pointer = useSyncExternalStore(controller.subscribePointer, controller.getPointer);
  const canvas = useRef<HTMLCanvasElement>(null);
  const image = pointer?.source === 'editing' ? working : original;
  useEffect(() => { const target = canvas.current; if (!target) return; const width = 180, height = 92, dpr = window.devicePixelRatio || 1; target.width = width * dpr; target.height = height * dpr; const context = target.getContext('2d'); if (!context) return; context.scale(dpr, dpr); context.clearRect(0, 0, width, height); if (!pointer || !image) return; context.imageSmoothingEnabled = false; context.drawImage(image, pointer.point.x - width / 8, pointer.point.y - height / 8, width / 4, height / 4, 0, 0, width, height); context.strokeStyle = getCanvasTheme().loupeCrosshair; context.beginPath(); context.moveTo(width / 2 - 5, height / 2); context.lineTo(width / 2 + 5, height / 2); context.moveTo(width / 2, height / 2 - 5); context.lineTo(width / 2, height / 2 + 5); context.stroke(); }, [pointer, image]);
  return <div className="loupe-preview"><div className="section-label">Magnifier loupe <span>400%</span></div><canvas ref={canvas} style={{ width: 180, height: 92 }} aria-label="400 percent source-pixel magnifier" /><small>{pointer ? `${pointer.source} · ${Math.round(pointer.point.x)}, ${Math.round(pointer.point.y)}` : 'Move pointer over a page'}</small></div>;
}
