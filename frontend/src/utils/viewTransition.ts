import { flushSync } from 'react-dom';

type DocumentWithVT = Document & {
  startViewTransition?: (cb: () => void) => { finished: Promise<void> };
};

/**
 * Progressive View Transitions helper for SPA route changes.
 * Respects `prefers-reduced-motion: reduce` and routes keyboard focus to the main page heading.
 */
export function runViewTransition(update: () => void, focusHeadingId = 'sp-page-heading') {
  const doc = document as DocumentWithVT;
  const prefersReduced =
    typeof window !== 'undefined' &&
    window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

  const focusHeading = () => {
    requestAnimationFrame(() => {
      document.getElementById(focusHeadingId)?.focus({ preventScroll: true });
    });
  };

  if (!doc.startViewTransition || prefersReduced) {
    update();
    focusHeading();
    return;
  }

  try {
    const transition = doc.startViewTransition(() => {
      flushSync(update);
    });
    transition.finished.finally(focusHeading);
  } catch {
    update();
    focusHeading();
  }
}
