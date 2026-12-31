import { useRef, type ButtonHTMLAttributes, type ReactNode } from 'react';
import { AlertTriangle, Check, ChevronDown, ChevronRight, Eye, EyeOff, Lock, Unlock } from 'lucide-react';

export function HfKbd({ children, className = '' }: { children: ReactNode; className?: string }) {
  return <kbd className={`hf-kbd ${className}`.trim()}>{children}</kbd>;
}

export function HfButton({
  variant = 'secondary',
  shortcut,
  className = '',
  children,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: 'primary' | 'secondary' | 'ghost';
  shortcut?: string;
}) {
  return (
    <button
      type="button"
      {...rest}
      className={`hf-btn hf-btn-${variant} ${className}`.trim()}
    >
      <span className="hf-btn-content">{children}</span>
      {shortcut && <HfKbd className={variant === 'primary' ? 'hf-kbd-on-primary' : ''}>{shortcut}</HfKbd>}
    </button>
  );
}

export function HfSegmented<T extends string>({
  value,
  options,
  onChange,
  disabled,
  ariaLabel,
  accentUnderline = false,
  compact = false,
  className = '',
}: {
  value: T;
  options: ReadonlyArray<{ value: T; label: ReactNode; title?: string; disabled?: boolean; badge?: ReactNode }>;
  onChange: (next: T) => void;
  disabled?: boolean;
  ariaLabel: string;
  accentUnderline?: boolean;
  compact?: boolean;
  className?: string;
}) {
  return (
    <div
      className={`hf-segmented ${compact ? 'is-compact' : ''} ${accentUnderline ? 'has-underline' : ''} ${className}`.trim()}
      role="group"
      aria-label={ariaLabel}
    >
      {options.map(opt => {
        const active = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            className={`hf-segmented-btn ${active ? 'is-active' : ''}`}
            aria-pressed={active}
            disabled={disabled || opt.disabled}
            title={opt.title}
            onClick={() => onChange(opt.value)}
          >
            <span className="hf-segmented-label">{opt.label}</span>
            {opt.badge}
          </button>
        );
      })}
    </div>
  );
}

export function HfScrubber({
  label,
  value,
  min,
  max,
  step = 1,
  unit = '',
  formatValue,
  disabled = false,
  onChange,
  onCommit,
  ariaLabel,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  formatValue?: (value: number) => string;
  disabled?: boolean;
  onChange: (value: number) => void;
  onCommit?: (value: number) => void;
  ariaLabel?: string;
}) {
  const trackRef = useRef<HTMLDivElement>(null);
  const draggingRef = useRef<{ startX: number; startVal: number; moved: boolean } | null>(null);
  const clamped = Math.max(min, Math.min(max, value));
  const pct = max > min ? ((clamped - min) / (max - min)) * 100 : 0;

  const snap = (raw: number) => {
    const bounded = Math.max(min, Math.min(max, raw));
    const snapped = Math.round((bounded - min) / step) * step + min;
    const decimals = step < 1 ? Math.min(3, String(step).split('.')[1]?.length ?? 2) : 0;
    return Number(Math.max(min, Math.min(max, snapped)).toFixed(decimals));
  };

  const valueFromClientX = (clientX: number) => {
    const el = trackRef.current;
    if (!el) return clamped;
    const rect = el.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / Math.max(1, rect.width)));
    return snap(min + ratio * (max - min));
  };

  const formatted = formatValue
    ? formatValue(clamped)
    : `${step < 1 ? clamped.toFixed(step === 0.01 ? 2 : 1) : Math.round(clamped)}${unit ? ` ${unit}` : ''}`;

  return (
    <div
      ref={trackRef}
      role="slider"
      tabIndex={disabled ? -1 : 0}
      aria-label={ariaLabel ?? label}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={clamped}
      aria-disabled={disabled}
      className={`hf-scrubber ${disabled ? 'is-disabled' : ''}`}
      onPointerDown={event => {
        if (disabled || event.button !== 0) return;
        event.preventDefault();
        event.currentTarget.setPointerCapture(event.pointerId);
        draggingRef.current = { startX: event.clientX, startVal: clamped, moved: false };
      }}
      onPointerMove={event => {
        const drag = draggingRef.current;
        if (!drag || disabled) return;
        const dx = event.clientX - drag.startX;
        if (Math.abs(dx) >= 2) drag.moved = true;
        if (!drag.moved) return;
        const width = Math.max(120, trackRef.current?.getBoundingClientRect().width ?? 200);
        const deltaVal = (dx / width) * (max - min);
        const next = snap(drag.startVal + deltaVal);
        if (next !== clamped) onChange(next);
      }}
      onPointerUp={event => {
        const drag = draggingRef.current;
        draggingRef.current = null;
        if (event.currentTarget.hasPointerCapture(event.pointerId)) {
          event.currentTarget.releasePointerCapture(event.pointerId);
        }
        if (!drag || disabled) return;
        if (!drag.moved) {
          const next = valueFromClientX(event.clientX);
          onChange(next);
          onCommit?.(next);
        } else {
          onCommit?.(clamped);
        }
      }}
      onPointerCancel={() => {
        draggingRef.current = null;
      }}
      onKeyDown={event => {
        if (disabled) return;
        const mult = event.shiftKey ? 5 : 1;
        if (event.key === 'ArrowRight' || event.key === 'ArrowUp') {
          event.preventDefault();
          const next = snap(clamped + step * mult);
          onChange(next);
          onCommit?.(next);
        } else if (event.key === 'ArrowLeft' || event.key === 'ArrowDown') {
          event.preventDefault();
          const next = snap(clamped - step * mult);
          onChange(next);
          onCommit?.(next);
        }
      }}
    >
      <div className="hf-scrubber-row">
        <span className="hf-scrubber-label">{label}</span>
        <span className="hf-scrubber-value">{formatted}</span>
      </div>
      <div className="hf-scrubber-rail" aria-hidden="true">
        <div className="hf-scrubber-fill-bar" style={{ width: `${pct}%` }}>
          <span className="hf-scrubber-thumb" />
        </div>
      </div>
    </div>
  );
}

export function HfToggle({
  label,
  checked,
  disabled = false,
  onChange,
}: {
  label: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      className={`hf-toggle-row ${checked ? 'is-on' : ''}`}
      onClick={() => onChange(!checked)}
    >
      <span className="hf-toggle-label">{label}</span>
      <span className={`hf-switch-track ${checked ? 'is-on' : ''}`} aria-hidden="true">
        <span className="hf-switch-knob" />
      </span>
    </button>
  );
}

export function HfColorSwatch({
  label,
  value,
  disabled = false,
  onChange,
  onCommit,
}: {
  label: string;
  value: string;
  disabled?: boolean;
  onChange: (hex: string) => void;
  onCommit?: () => void;
}) {
  const hex = (value || '#111216').toUpperCase();
  return (
    <label className={`hf-swatch-row ${disabled ? 'is-disabled' : ''}`}>
      <span className="hf-swatch-box" style={{ backgroundColor: value }} aria-hidden="true" />
      <span className="hf-swatch-label">{label}</span>
      <span className="hf-swatch-hex">{hex}</span>
      <input
        type="color"
        aria-label={label}
        value={value}
        disabled={disabled}
        onChange={e => onChange(e.target.value)}
        onBlur={onCommit}
        className="hf-swatch-input"
      />
    </label>
  );
}

export function HfToggleSwatch({
  label,
  value,
  checked,
  disabled = false,
  onColorChange,
  onColorCommit,
  onToggle,
}: {
  label: string;
  value: string;
  checked: boolean;
  disabled?: boolean;
  onColorChange: (hex: string) => void;
  onColorCommit?: () => void;
  onToggle: (next: boolean) => void;
}) {
  const hex = (value || '#FFFFFF').toUpperCase();
  return (
    <div className={`hf-toggle-swatch-row ${disabled ? 'is-disabled' : ''}`}>
      <label className="hf-swatch-trigger" title={`${label} color`}>
        <span className="hf-swatch-box" style={{ backgroundColor: value }} aria-hidden="true" />
        <input
          type="color"
          aria-label={`${label} color`}
          value={value}
          disabled={disabled}
          onChange={e => onColorChange(e.target.value)}
          onBlur={onColorCommit}
          className="hf-swatch-input"
        />
      </label>
      <span className="hf-swatch-label">{label}</span>
      <span className="hf-swatch-hex">{hex}</span>
      <button
        type="button"
        role="switch"
        aria-label={`Toggle ${label}`}
        aria-checked={checked}
        disabled={disabled}
        className={`hf-switch-track ${checked ? 'is-on' : ''}`}
        onClick={() => onToggle(!checked)}
      >
        <span className="hf-switch-knob" />
      </button>
    </div>
  );
}

export function HfLayerRow({
  name,
  visible,
  locked,
  opacity,
  visibleDisabled = false,
  lockable = false,
  onToggleVisible,
  onToggleLock,
  onOpacityChange,
}: {
  name: string;
  visible: boolean;
  locked?: boolean;
  opacity: number;
  visibleDisabled?: boolean;
  lockable?: boolean;
  onToggleVisible: () => void;
  onToggleLock?: () => void;
  onOpacityChange?: (next: number) => void;
}) {
  return (
    <div className={`hf-layer-row ${visible ? '' : 'is-hidden'}`}>
      <button
        type="button"
        className="hf-layer-eye"
        aria-label={`Toggle ${name} visibility`}
        aria-pressed={visible}
        disabled={visibleDisabled}
        onClick={onToggleVisible}
      >
        {visible ? <Eye size={15} strokeWidth={1.5} /> : <EyeOff size={15} strokeWidth={1.5} />}
      </button>
      <span className="hf-layer-name">{name}</span>
      {lockable && (
        <button
          type="button"
          className={`hf-layer-lock ${locked ? 'is-locked' : ''}`}
          aria-label={locked ? `Unlock ${name}` : `Lock ${name}`}
          aria-pressed={Boolean(locked)}
          title={locked ? 'Locked' : 'Unlocked'}
          onClick={onToggleLock}
        >
          {locked ? <Lock size={12} strokeWidth={1.5} /> : <Unlock size={12} strokeWidth={1.5} />}
        </button>
      )}
      {onOpacityChange ? (
        <button
          type="button"
          className="hf-layer-opacity"
          title="Click to cycle opacity (100% / 60% / 30%)"
          onClick={() => onOpacityChange(opacity >= 90 ? 60 : opacity >= 45 ? 30 : 100)}
        >
          {Math.round(opacity)}%
        </button>
      ) : (
        <span className="hf-layer-opacity">{Math.round(opacity)}%</span>
      )}
    </div>
  );
}

export function HfStatusChip({
  variant,
  label,
  onClick,
  title,
  className = '',
}: {
  variant: 'ok' | 'warn' | 'err';
  label: string;
  onClick?: () => void;
  title?: string;
  className?: string;
}) {
  const icon =
    variant === 'ok' ? (
      <Check size={12} strokeWidth={2} aria-hidden="true" />
    ) : variant === 'err' ? (
      <AlertTriangle size={12} strokeWidth={1.75} aria-hidden="true" />
    ) : (
      <span className="hf-status-dot" aria-hidden="true" />
    );

  if (onClick) {
    return (
      <button type="button" className={`hf-status-chip is-${variant} is-clickable ${className}`.trim()} onClick={onClick} title={title}>
        {icon}
        <span>{label}</span>
      </button>
    );
  }
  return (
    <span className={`hf-status-chip is-${variant} ${className}`.trim()} title={title}>
      {icon}
      <span>{label}</span>
    </span>
  );
}

export function HfDisclosureCard({
  title,
  icon,
  open,
  onToggle,
  children,
}: {
  title: string;
  icon?: ReactNode;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  return (
    <div className={`hf-disclosure-card ${open ? 'is-open' : ''}`}>
      <button
        type="button"
        className="hf-disclosure-header"
        aria-expanded={open}
        onClick={onToggle}
      >
        <span className="hf-disclosure-title">
          {icon && <span className="hf-disclosure-icon" aria-hidden="true">{icon}</span>}
          <span>{title}</span>
        </span>
        {open ? (
          <ChevronDown size={15} strokeWidth={1.5} className="hf-disclosure-chevron" aria-hidden="true" />
        ) : (
          <ChevronRight size={15} strokeWidth={1.5} className="hf-disclosure-chevron" aria-hidden="true" />
        )}
      </button>
      {open && <div className="hf-disclosure-body yw-disclosure-reveal">{children}</div>}
    </div>
  );
}

export function HfCommandRow({
  icon,
  title,
  shortcut,
  selected,
  onSelect,
  onHover,
}: {
  icon: ReactNode;
  title: string;
  shortcut?: string;
  selected: boolean;
  onSelect: () => void;
  onHover: () => void;
}) {
  return (
    <button
      type="button"
      role="option"
      aria-selected={selected}
      className={`hf-command-row ${selected ? 'is-selected' : ''}`}
      onClick={onSelect}
      onMouseEnter={onHover}
    >
      <span className="hf-command-icon" aria-hidden="true">{icon}</span>
      <span className="hf-command-title">{title}</span>
      {shortcut && <HfKbd>{shortcut}</HfKbd>}
    </button>
  );
}
