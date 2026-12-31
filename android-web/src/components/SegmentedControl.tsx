import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';

export interface SegmentedOption<T extends string> {
  value: T;
  label: React.ReactNode;
  ariaLabel?: string;
}

export interface SegmentedControlProps<T extends string> {
  options: SegmentedOption<T>[];
  value: T;
  onChange: (next: T) => void;
  className?: string;
  size?: 'sm' | 'md';
  fullWidth?: boolean;
  ariaLabel?: string;
}

/**
 * GPU-composited sliding segmented control.
 * Uses `clip-path: inset(... round 8px)` on a full-track indicator layer so switching tabs
 * never animates layout `width` and never distorts rounded corners.
 */
export function SegmentedControl<T extends string>({
  options,
  value,
  onChange,
  className = '',
  size = 'sm',
  fullWidth = false,
  ariaLabel,
}: SegmentedControlProps<T>) {
  const trackRef = useRef<HTMLDivElement | null>(null);
  const btnRefs = useRef<Map<string, HTMLButtonElement>>(new Map());
  const [inset, setInset] = useState<{ left: number; right: number; ready: boolean }>({
    left: 3,
    right: 3,
    ready: false,
  });
  const [animated, setAnimated] = useState(false);

  const measure = useCallback(() => {
    const track = trackRef.current;
    const activeBtn = btnRefs.current.get(value);
    if (!track || !activeBtn) return;
    const trackW = track.clientWidth;
    if (trackW <= 0) return;
    const left = activeBtn.offsetLeft;
    const right = Math.max(0, trackW - (activeBtn.offsetLeft + activeBtn.offsetWidth));
    setInset((prev) => {
      if (prev.ready && Math.abs(prev.left - left) < 0.5 && Math.abs(prev.right - right) < 0.5) {
        return prev;
      }
      return { left, right, ready: true };
    });
  }, [value]);

  useLayoutEffect(() => {
    measure();
  }, [measure, options.length]);

  useEffect(() => {
    if (!inset.ready || animated) return;
    const raf = window.requestAnimationFrame(() => setAnimated(true));
    return () => window.cancelAnimationFrame(raf);
  }, [inset.ready, animated]);

  useEffect(() => {
    const track = trackRef.current;
    if (!track) return;
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(() => measure()) : null;
    ro?.observe(track);
    window.addEventListener('resize', measure);
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', measure);
    };
  }, [measure]);

  return (
    <div
      ref={trackRef}
      role="tablist"
      aria-label={ariaLabel}
      className={`omn-seg omn-seg-${size} ${fullWidth ? 'omn-seg-full' : ''} ${className}`}
    >
      <div
        aria-hidden="true"
        className={`omn-seg-thumb ${animated ? 'animated' : ''}`}
        style={{
          clipPath: `inset(3px ${inset.right}px 3px ${inset.left}px round 8px)`,
          opacity: inset.ready ? 1 : 0,
        }}
      />
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={opt.value}
            ref={(el) => {
              if (el) btnRefs.current.set(opt.value, el);
              else btnRefs.current.delete(opt.value);
            }}
            type="button"
            role="tab"
            aria-selected={active}
            aria-label={opt.ariaLabel}
            className={`omn-seg-btn ${active ? 'active' : ''}`}
            onClick={() => {
              if (opt.value !== value) onChange(opt.value);
            }}
          >
            {opt.label}
          </button>
        );
      })}
    </div>
  );
}
