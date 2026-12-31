import { useEffect, useRef, useState } from 'react';

/**
 * Apple Fluid Interfaces rubber-band resistance past a boundary.
 * As overshoot grows, incremental displacement asymptotically slows instead of hard-stopping.
 */
export function rubberband(overshoot: number, dimension: number, constant = 0.55): number {
  if (dimension <= 0) return 0;
  return (overshoot * dimension * constant) / (dimension + constant * Math.abs(overshoot));
}

/**
 * Apple UIScrollView exponential momentum projection.
 * Projects resting displacement in px from release velocity (px/s).
 */
export function projectMomentum(velocityPxPerSec: number, decelerationRate = 0.994): number {
  return ((velocityPxPerSec / 1000) * decelerationRate) / (1 - decelerationRate);
}

/**
 * Rolling pointer velocity tracker over the most recent ~90ms of pointer samples.
 * Returns velocity in px/s along the tracked axis.
 */
export class AxisVelocityTracker {
  private samples: { pos: number; time: number }[] = [];

  reset(pos: number, time = performance.now()): void {
    this.samples = [{ pos, time }];
  }

  push(pos: number, time = performance.now()): void {
    this.samples.push({ pos, time });
    const cutoff = time - 95;
    while (this.samples.length > 2 && this.samples[0].time < cutoff) {
      this.samples.shift();
    }
  }

  /** Velocity in px/s (positive = moving toward positive axis). */
  velocity(now = performance.now()): number {
    if (this.samples.length < 2) return 0;
    const latest = this.samples[this.samples.length - 1];
    if (now - latest.time > 110) return 0;
    const oldest = this.samples[0];
    const dt = latest.time - oldest.time;
    if (dt < 4) return 0;
    return ((latest.pos - oldest.pos) / dt) * 1000;
  }
}

export function prefersReducedMotion(): boolean {
  if (typeof window === 'undefined' || !window.matchMedia) return false;
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

export type PresenceStage = 'unmounted' | 'entering' | 'entered' | 'exiting';

/**
 * Interruptible presence lifecycle hook.
 * Keeps an overlay mounted during its exit transition, and seamlessly reverses
 * back into 'entered' if reopened mid-exit.
 */
export function usePresence(open: boolean, exitMs = 220): {
  mounted: boolean;
  stage: PresenceStage;
} {
  const [mounted, setMounted] = useState(open);
  const [stage, setStage] = useState<PresenceStage>(open ? 'entered' : 'unmounted');
  const timerRef = useRef<number | null>(null);
  const rafRef = useRef<number | null>(null);

  useEffect(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    if (rafRef.current !== null) {
      window.cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }

    if (open) {
      setMounted(true);
      setStage((prev) => (prev === 'entered' ? 'entered' : 'entering'));
      rafRef.current = window.requestAnimationFrame(() => {
        rafRef.current = window.requestAnimationFrame(() => {
          setStage('entered');
        });
      });
    } else if (mounted) {
      const dur = prefersReducedMotion() ? 120 : exitMs;
      setStage('exiting');
      timerRef.current = window.setTimeout(() => {
        setMounted(false);
        setStage('unmounted');
      }, dur);
    }

    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
      if (rafRef.current !== null) {
        window.cancelAnimationFrame(rafRef.current);
        rafRef.current = null;
      }
    };
  }, [open, exitMs]);

  return { mounted, stage };
}
