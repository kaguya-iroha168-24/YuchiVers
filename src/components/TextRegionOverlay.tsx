import { memo, useEffect, useRef, useSyncExternalStore } from 'react';
import type { TypographyRender } from '../api';
import type { Point } from '../ui/viewport';
import { editRegion, RegionInteraction, type RegionHandle, type RegionRect } from '../ui/regionEditing';

const handles = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'] as const;
type Gesture = { id: string; rect: number[]; handle: RegionHandle; start: Point; pointer: number; element: HTMLElement; moved: boolean };
type LiveTextPreview = {
  family: string;
  size: number;
  weight: number;
  italic: boolean;
  color: string;
  alignment: 'left' | 'center' | 'right';
  lineHeight: number;
  strokeWidth: number;
  strokeColor: string;
  padding: number;
  rotation?: number;
  autoFit?: boolean;
  useLiveFallback: boolean;
};

type RegionObject = { id: string; rect: number[]; text: string; number?: number; locked?: boolean; bubbleBound?: boolean; shape?: 'rect' | 'rounded'; cornerRadius?: number; status?: 'raw' | 'draft' | 'done' | 'error' | 'excluded'; overflow?: boolean; reorderNumber?: number | null; livePreview?: LiveTextPreview; isManual?: boolean; isCleaned?: boolean };

export const TextRegionOverlay = memo(function TextRegionOverlay(props: {
  regions: RegionObject[]; selected: string | null; scale: number; offset: Point; width: number; height: number; imageWidth: number; imageHeight: number;
  enabled: boolean; showSelection: boolean; controller: RegionInteraction;
  onSelect: (id: string) => void; onEdit: (region: RegionObject) => void;
  onCommit: (id: string, rect: RegionRect) => Promise<void>; onGesture: (active: boolean) => void;
  onPointer: (point: Point) => void; onWheel: (event: WheelEvent) => void;
  candidate?: boolean; reviewIds?: Set<string>; selectedIds?: Set<string>; onMultiSelect?: (id: string, multi: boolean) => void; typography?: boolean; images?: Record<string, TypographyRender>; showCovers?: boolean;
  showHighlight?: boolean; selectionOnly?: boolean; numberedText?: boolean;
  reorderMode?: boolean; reorderOrder?: Record<string, number>; onReorderClick?: (id: string) => void;
}) {
  const draft = useSyncExternalStore(props.controller.subscribe, props.controller.getSnapshot);
  const gesture = useRef<Gesture | null>(null);
  const surface = useRef<HTMLDivElement>(null);
  const wheel = useRef(props.onWheel); wheel.current = props.onWheel;
  useEffect(() => { const node = surface.current; if (!node) return; const listener = (event: WheelEvent) => wheel.current(event); node.addEventListener('wheel', listener, { passive: false }); return () => node.removeEventListener('wheel', listener); }, []);
  const cancelRef = useRef<() => void>(() => {});
  const cancel = () => {
    const current = gesture.current;
    if (!current) return;
    gesture.current = null;
    if (current.element.hasPointerCapture(current.pointer)) current.element.releasePointerCapture(current.pointer);
    props.controller.flush(null); props.onGesture(false);
  };
  cancelRef.current = cancel;
  useEffect(() => { const reset = () => cancelRef.current(); window.addEventListener('blur', reset); return () => { window.removeEventListener('blur', reset); reset(); }; }, []);
  useEffect(() => { if (!props.enabled) cancelRef.current(); }, [props.enabled]);
  const begin = (event: React.PointerEvent<HTMLElement>, region: RegionObject, handle: RegionHandle) => {
    if (!props.enabled || event.button !== 0) return;
    event.preventDefault(); event.stopPropagation();
    if (props.reorderMode) { event.preventDefault(); event.stopPropagation(); props.onReorderClick?.(region.id); return; }
    if ((props.candidate || props.numberedText) && (event.ctrlKey || event.metaKey || event.shiftKey)) { event.preventDefault(); event.stopPropagation(); props.onMultiSelect?.(region.id, true); return; }
    if (props.selectionOnly) { event.currentTarget.focus({ preventScroll: true }); props.onSelect(region.id); return; }
    if (props.selected !== region.id) props.onSelect(region.id);
    event.currentTarget.focus({ preventScroll: true });
    if (region.locked) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    gesture.current = { id: region.id, rect: [...region.rect], handle, start: { x: event.clientX, y: event.clientY }, pointer: event.pointerId, element: event.currentTarget, moved: false };
    props.onGesture(true);
  };
  const position = (event: React.PointerEvent): RegionRect | null => {
    const current = gesture.current; if (!current || current.pointer !== event.pointerId) return null;
    const delta = { x: event.clientX - current.start.x, y: event.clientY - current.start.y };
    current.moved ||= Math.hypot(delta.x, delta.y) >= 3;
    return editRegion(current.rect, current.handle, { x: delta.x / props.scale, y: delta.y / props.scale }, { width: props.imageWidth, height: props.imageHeight });
  };
  const handleScale = Math.min(1.42, Math.max(1, 0.9 + props.scale * 0.18));
  return <div ref={surface} className="text-region-overlays">
    <div
      className="text-region-overlays-stage"
      style={{
        transform: `translate3d(${props.offset.x}px, ${props.offset.y}px, 0)`,
        ['--yw-handle-scale' as string]: handleScale.toFixed(3),
      }}
    >
    {props.regions.map((region, index) => {
      const rect = draft?.id === region.id ? draft.rect : region.rect;
      const [x, y, width, height] = rect;
      const relLeft = x * props.scale, relTop = y * props.scale;
      const left = props.offset.x + relLeft, top = props.offset.y + relTop;
      const w = width * props.scale, h = height * props.scale;
      const raster = props.images?.[region.id];
      const cover = props.showCovers && raster?.coverPng ? raster.coverRect : null;
      const anchor = props.showCovers ? raster?.overlayOrigin : null;
      const showInk = raster && (!props.showCovers || !region.bubbleBound || anchor);
      // Never replace Rust PNG with browser CSS wrap on overflow — Rust is the single source of truth (preview === export).
      const useFallbackText = Boolean(props.typography && region.livePreview && region.text.trim() && (region.livePreview.useLiveFallback || !showInk));
      const bleedX = raster?.bleedX ?? 0;
      const bleedY = raster?.bleedY ?? 0;
      const lp = region.livePreview;
      const fallbackFontSize = lp
        ? (lp.autoFit && raster?.effectiveSize && !lp.useLiveFallback ? raster.effectiveSize : lp.size)
        : 14;
      const nativeRadius = !props.typography && region.shape === 'rounded'
        ? Math.max(0, Math.min(region.cornerRadius ?? Math.round(Math.min(width, height) * 0.24), Math.min(width, height) * 0.50))
        : 0;
      const borderRadiusStyle = !props.typography
        ? (nativeRadius > 0
            ? `${(nativeRadius * props.scale).toFixed(1)}px`
            : `${Math.min(5, Math.max(2, Math.min(w, h) * 0.1)).toFixed(1)}px`)
        : undefined;
      const isDraggingThis = draft?.id === region.id;
      const badgeNum = String(region.number ?? index + 1);
      const intersects = (a: number, b: number, c: number, d: number) => a + c >= -120 && b + d >= -120 && a <= props.width + 120 && b <= props.height + 120;
      if (!intersects(left, top, w, h) && !(cover && intersects(props.offset.x + cover[0] * props.scale, props.offset.y + cover[1] * props.scale, cover[2] * props.scale, cover[3] * props.scale))) return null;
      const active = (props.selectedIds ? props.selectedIds.has(region.id) : region.id === props.selected) && (props.showHighlight ?? props.showSelection);
      const isMulti = Boolean(!props.reorderMode && props.selectedIds && props.selectedIds.size >= 2 && props.selectedIds.has(region.id));
      const reorderStep = region.reorderNumber ?? props.reorderOrder?.[region.id] ?? null;
      const isReorderAssigned = Boolean(props.reorderMode && reorderStep !== null && reorderStep !== undefined);
      const isReorderPending = Boolean(props.reorderMode && (reorderStep === null || reorderStep === undefined));
      const statusClass = region.status ? `status-${region.status}` : 'status-raw';
      const manualClass = region.isManual ? `is-manual-lasso ${region.isCleaned ? 'is-manual-cleaned' : ''}` : '';
      return <div key={region.id} data-text-region={props.typography ? undefined : region.id} data-dialogue={props.typography ? region.id : undefined} role="button" aria-label={`${props.candidate ? (region.isManual ? 'Lasso Bubble' : 'Bubble') : props.typography ? 'Dialogue' : 'Text region'} ${String(region.number ?? index + 1).padStart(2, '0')}: ${region.text || 'empty text'}`} aria-pressed={active} tabIndex={props.enabled ? 0 : -1}
        className={`text-region-box ${props.typography ? 'typography-region-box' : ''} ${props.candidate ? `candidate-region-box ${statusClass}` : ''} ${props.numberedText ? 'source-detection-box' : ''} ${manualClass} ${props.reviewIds?.has(region.id) ? 'needs-review' : ''} ${active ? 'is-selected' : ''} ${isDraggingThis ? 'is-resizing' : ''} ${isMulti ? 'is-multi-selected' : ''} ${props.typography && region.overflow ? 'is-overflowing' : ''} ${isReorderAssigned ? 'is-reorder-assigned' : ''} ${isReorderPending ? 'is-reorder-pending' : ''}`} style={{ left: relLeft, top: relTop, width: w, height: h, borderRadius: borderRadiusStyle, pointerEvents: props.enabled ? 'auto' : 'none', zIndex: (props.candidate || props.numberedText) && (active || isDraggingThis || isReorderAssigned || (region.isManual && !region.isCleaned)) ? 4 : undefined }}
        onPointerDown={event => begin(event, region, 'move')}
        onPointerMove={event => { const next = position(event); if (next && gesture.current?.moved) props.controller.update({ id: region.id, rect: next }); const bounds = event.currentTarget.getBoundingClientRect(); const native = { x: x + (event.clientX - bounds.left) / props.scale, y: y + (event.clientY - bounds.top) / props.scale }; if (!gesture.current) props.onPointer(native); }}
        onPointerUp={event => {
          const current = gesture.current, next = position(event);
          if (!current) return;
          gesture.current = null;
          if (current.element.hasPointerCapture(current.pointer)) current.element.releasePointerCapture(current.pointer);
          if (current.moved && next && next.some((value, i) => value !== current.rect[i])) {
            props.controller.flush({ id: current.id, rect: next });
            void props.onCommit(current.id, next).catch(() => {}).finally(() => { props.controller.flush(null); props.onGesture(false); });
          } else { props.controller.flush(null); props.onGesture(false); }
        }}
        onPointerCancel={cancel} onLostPointerCapture={() => { if (gesture.current) cancel(); }}
        onDoubleClick={event => { if (props.enabled && !props.reorderMode && !region.locked) { event.stopPropagation(); props.onEdit(region); } }}
        onKeyDown={event => { if (event.key === 'Escape' && !props.reorderMode) { event.stopPropagation(); cancel(); } if (event.key === 'Enter' && props.enabled && !props.reorderMode) { event.preventDefault(); event.stopPropagation(); props.onSelect(region.id); if (!region.locked) props.onEdit(region); } }}>
        {props.reorderMode
          ? <span className={`candidate-number ${isReorderAssigned ? 'is-reorder-badge' : 'is-reorder-pending-badge'}`}>{isReorderAssigned ? `#${String(reorderStep).padStart(2, '0')} ✓` : 'Click'}</span>
          : <>
              {props.candidate && <span className={`candidate-number ${statusClass} ${region.isManual ? 'is-manual-badge' : ''}`}>{badgeNum}{region.isManual ? (region.isCleaned ? ' · L ✓' : ' · L') : (props.reviewIds?.has(region.id) ? ' · ?' : '')}</span>}
              {props.typography && region.overflow && <span className="overflow-warning-badge" title="Text exceeds box bounds — resize box or click Fit Box to Text">!</span>}
            </>}
        {props.numberedText && !props.reorderMode && <span className={`source-detection-number ${region.isManual ? 'is-manual-badge' : ''}`}>{badgeNum}{region.isManual ? (region.isCleaned ? ' · L ✓' : ' · L') : ''}</span>}
        {isDraggingThis && !props.typography && <span className="region-resize-dims" aria-hidden="true">{Math.round(width)} × {Math.round(height)}</span>}
        {cover && raster?.coverPng && <img className="typography-cover" src={`data:image/png;base64,${raster.coverPng}`} style={{ left: (cover[0] - x) * props.scale, top: (cover[1] - y) * props.scale, width: cover[2] * props.scale, height: cover[3] * props.scale, maxWidth: 'none', maxHeight: 'none' }} draggable={false} alt="" />}
        {useFallbackText && lp ? (() => {
          const rotDeg = lp.rotation ?? 0;
          const isRotated = Math.abs(rotDeg) > 0.25;
          const normRot = ((rotDeg % 360) + 360) % 360;
          const nearVertical = Math.abs(Math.min(normRot, 360 - normRot) - 90) <= 45;
          const padPx = Math.max(0, lp.padding) * props.scale;
          const innerW = Math.max(8, width * props.scale - padPx * 2);
          const innerH = Math.max(8, height * props.scale - padPx * 2);
          return (
            <div
              aria-hidden="true"
              style={{
                position: 'absolute',
                inset: `${padPx}px`,
                display: 'flex',
                alignItems: 'center',
                justifyContent: isRotated
                  ? 'center'
                  : lp.alignment === 'left'
                    ? 'flex-start'
                    : lp.alignment === 'right'
                      ? 'flex-end'
                      : 'center',
                pointerEvents: 'none',
                userSelect: 'none',
                overflow: isRotated ? 'visible' : 'hidden',
              }}
            >
              <div
                style={{
                  width: isRotated ? `${nearVertical ? innerH : innerW}px` : '100%',
                  flexShrink: isRotated ? 0 : undefined,
                  fontFamily: `"${lp.family}", "Comic Sans MS", "Plus Jakarta Sans", sans-serif`,
                  fontSize: `${Math.max(4, fallbackFontSize * props.scale)}px`,
                  fontWeight: lp.weight,
                  fontStyle: lp.italic ? 'italic' : 'normal',
                  color: lp.color,
                  textAlign: lp.alignment,
                  lineHeight: lp.lineHeight,
                  whiteSpace: 'pre-wrap',
                  wordBreak: 'normal',
                  overflowWrap: 'break-word',
                  paintOrder: 'stroke fill',
                  transform: isRotated ? `rotate(${rotDeg}deg)` : undefined,
                  transformOrigin: isRotated ? 'center center' : undefined,
                  WebkitTextStroke: lp.strokeWidth > 0 ? `${Math.max(0.5, lp.strokeWidth * props.scale)}px ${lp.strokeColor}` : undefined,
                }}
              >
                {region.text}
              </div>
            </div>
          );
        })() : (
          showInk && (
            <img
              className="typography-raster"
              src={`data:image/png;base64,${raster.png}`}
              style={
                anchor
                  ? {
                      inset: 'auto',
                      left: (anchor[0] - x) * props.scale,
                      top: (anchor[1] - y) * props.scale,
                      width: raster.width * props.scale,
                      height: raster.height * props.scale,
                      maxWidth: 'none',
                      maxHeight: 'none',
                    }
                  : bleedX > 0 || bleedY > 0
                    ? {
                        inset: 'auto',
                        left: -bleedX * props.scale,
                        top: -bleedY * props.scale,
                        width: raster.width * props.scale,
                        height: raster.height * props.scale,
                        maxWidth: 'none',
                        maxHeight: 'none',
                      }
                    : { maxWidth: 'none', maxHeight: 'none' }
              }
              draggable={false}
              alt=""
            />
          )
        )}
        {active && props.showSelection && !region.locked && (w >= 14 || h >= 14) && handles.filter(handle => {
          if (handle === 'n' || handle === 's') return w >= 42;
          if (handle === 'e' || handle === 'w') return h >= 42;
          return true;
        }).map(handle => <span key={handle} role="button" tabIndex={props.enabled ? 0 : -1} aria-label={`Resize ${props.candidate ? 'bubble' : props.typography ? 'dialogue' : 'text region'} ${handle}`} className={`text-region-handle handle-${handle}`} onPointerDown={event => begin(event, region, handle)} />)}
      </div>;
    })}
    </div>
  </div>;
});
