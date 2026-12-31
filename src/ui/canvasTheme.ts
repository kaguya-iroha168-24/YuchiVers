/**
 * Single source of truth for Konva / HTML5 Canvas colors, sourced directly from
 * CSS custom properties in src/design/tokens.css (Graphite Night + Calm Blue).
 * Never tints manga page artwork.
 */
export interface CanvasTheme {
  bgCanvas: string;
  accent: string;
  accentText: string;
  accentSelection: string;
  selectionStroke: string;
  selectionFill: string;
  minimapViewport: string;
  loupeCrosshair: string;
  brushAdd: string;
  brushErase: string;
  brushRestore: string;
  statusOk: string;
  statusWarn: string;
  statusError: string;
}

const FALLBACK_THEME: CanvasTheme = {
  bgCanvas: '#08080A',
  accent: '#2F6BEA',
  accentText: '#7FAEFF',
  accentSelection: 'rgba(47, 107, 234, 0.18)',
  selectionStroke: '#2F6BEA',
  selectionFill: 'rgba(47, 107, 234, 0.18)',
  minimapViewport: '#2F6BEA',
  loupeCrosshair: '#2F6BEA',
  brushAdd: '#2F6BEA',
  brushErase: '#E5848A',
  brushRestore: '#3FA66B',
  statusOk: '#3FA66B',
  statusWarn: '#D4A74A',
  statusError: '#E5848A',
};

function readToken(name: string, fallback: string): string {
  try {
    if (typeof window === 'undefined' || !window.document?.documentElement || typeof window.getComputedStyle !== 'function') {
      return fallback;
    }
    const val = window.getComputedStyle(window.document.documentElement).getPropertyValue(name).trim();
    return val || fallback;
  } catch {
    return fallback;
  }
}

export function getCanvasTheme(): CanvasTheme {
  const accent = readToken('--accent', FALLBACK_THEME.accent);
  const accentSelection = readToken('--accent-selection', FALLBACK_THEME.accentSelection);
  const statusOk = readToken('--ok', FALLBACK_THEME.statusOk);
  const statusWarn = readToken('--warn', FALLBACK_THEME.statusWarn);
  const statusError = readToken('--error', FALLBACK_THEME.statusError);
  return {
    bgCanvas: readToken('--bg-canvas', FALLBACK_THEME.bgCanvas),
    accent,
    accentText: readToken('--accent-text', FALLBACK_THEME.accentText),
    accentSelection,
    selectionStroke: accent,
    selectionFill: accentSelection,
    minimapViewport: accent,
    loupeCrosshair: accent,
    brushAdd: accent,
    brushErase: statusError,
    brushRestore: statusOk,
    statusOk,
    statusWarn,
    statusError,
  };
}
