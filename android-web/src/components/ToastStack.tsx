import React, { useEffect, useRef } from 'react';
import { IconAlertCircle, IconCheckCircle, IconInfo } from '../icons';
import { AxisVelocityTracker, usePresence } from '../motion/physics';

export type ToastTone = 'info' | 'success' | 'error';

export interface ToastItem {
  id: number;
  message: string;
  tone: ToastTone;
}

export interface ToastStackProps {
  toast: ToastItem | null;
  hasBottomDock?: boolean;
  onDismiss: () => void;
}

export const ToastStack: React.FC<ToastStackProps> = ({
  toast,
  hasBottomDock = false,
  onDismiss,
}) => {
  const latestRef = useRef<ToastItem | null>(toast);
  if (toast) latestRef.current = toast;

  const { mounted, stage } = usePresence(Boolean(toast), 200);
  const pillRef = useRef<HTMLDivElement | null>(null);
  const dragRef = useRef<{ active: boolean; startY: number; dy: number }>({
    active: false,
    startY: 0,
    dy: 0,
  });
  const velocityRef = useRef(new AxisVelocityTracker());

  useEffect(() => {
    if (pillRef.current && stage === 'entered') {
      pillRef.current.style.transform = '';
      pillRef.current.style.opacity = '';
    }
  }, [toast?.id, stage]);

  if (!mounted || !latestRef.current) return null;
  const active = latestRef.current;

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    dragRef.current = { active: true, startY: e.clientY, dy: 0 };
    velocityRef.current.reset(e.clientY);
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // Synthetic pointer events in tests
    }
    e.currentTarget.style.transition = 'none';
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragRef.current.active || !pillRef.current) return;
    const rawDy = e.clientY - dragRef.current.startY;
    // Bottom-anchored toast: resists pulling up, glides smoothly down to dismiss
    const dy = rawDy < 0 ? rawDy * 0.25 : rawDy;
    dragRef.current.dy = dy;
    velocityRef.current.push(e.clientY);
    pillRef.current.style.transform = `translate3d(-50%, ${dy}px, 0)`;
    pillRef.current.style.opacity = String(Math.max(0.25, 1 - Math.max(0, dy) / 72));
  };

  const handlePointerUp = () => {
    if (!dragRef.current.active || !pillRef.current) return;
    dragRef.current.active = false;
    const dy = dragRef.current.dy;
    const vel = velocityRef.current.velocity();
    pillRef.current.style.transition = '';
    if (dy > 22 || vel > 260) {
      onDismiss();
    } else {
      pillRef.current.style.transform = '';
      pillRef.current.style.opacity = '';
    }
  };

  const icon =
    active.tone === 'success' ? (
      <IconCheckCircle size={15} className="toast-tone-icon success" />
    ) : active.tone === 'error' ? (
      <IconAlertCircle size={15} className="toast-tone-icon error" />
    ) : (
      <IconInfo size={15} className="toast-tone-icon info" />
    );

  return (
    <div
      ref={pillRef}
      role="status"
      aria-live="polite"
      className={`studio-toast tone-${active.tone} stage-${stage} ${hasBottomDock ? 'above-dock' : ''}`}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={handlePointerUp}
      onPointerCancel={handlePointerUp}
    >
      {icon}
      <span className="studio-toast-text">{active.message}</span>
    </div>
  );
};
