import { useEffect, useRef } from 'react';

interface BackEntry {
  id: number;
  handler: () => void;
}

const stack: BackEntry[] = [];
let nextId = 1;
let escapeInstalled = false;

function installEscapeListener(): void {
  if (escapeInstalled || typeof window === 'undefined') return;
  escapeInstalled = true;
  window.addEventListener('keydown', (e: KeyboardEvent) => {
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    if (popAndRunBackHandler()) {
      e.preventDefault();
      e.stopPropagation();
    }
  });
}

export function pushBackHandler(handler: () => void): () => void {
  installEscapeListener();
  const id = nextId++;
  stack.push({ id, handler });
  return () => {
    const idx = stack.findIndex((item) => item.id === id);
    if (idx !== -1) stack.splice(idx, 1);
  };
}

export function popAndRunBackHandler(): boolean {
  if (stack.length === 0) return false;
  const top = stack[stack.length - 1];
  top.handler();
  return true;
}

export function useBackHandler(active: boolean, onBack: () => void): void {
  const fnRef = useRef(onBack);
  fnRef.current = onBack;
  useEffect(() => {
    if (!active) return;
    return pushBackHandler(() => fnRef.current());
  }, [active]);
}
