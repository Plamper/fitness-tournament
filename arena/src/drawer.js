const FOCUSABLE_SELECTOR = [
  'a[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  '[tabindex]:not([tabindex="-1"])',
].join(', ');

export function mountLogDrawer() {
  const drawer = document.getElementById('log-drawer');
  if (!drawer || drawer.dataset.drawerBound) return;
  drawer.dataset.drawerBound = '1';

  const backdrop = document.getElementById('log-drawer-backdrop');
  const getOpeners = () => Array.from(document.querySelectorAll('[data-drawer-open]'));

  let isOpen = drawer.classList.contains('is-open');
  let lastOpener = null;

  const setOpen = (nextOpen, opener = null) => {
    isOpen = Boolean(nextOpen);
    drawer.classList.toggle('is-open', isOpen);
    drawer.setAttribute('aria-hidden', String(!isOpen));

    if (backdrop) {
      backdrop.classList.toggle('is-open', isOpen);
      backdrop.setAttribute('aria-hidden', String(!isOpen));
    }

    getOpeners().forEach((btn) => {
      btn.setAttribute('aria-expanded', String(isOpen));
    });

    if (isOpen) {
      lastOpener = opener || document.activeElement;
      document.body.style.overflow = 'hidden';
      const firstFocusable = drawer.querySelector(FOCUSABLE_SELECTOR);
      if (firstFocusable && typeof firstFocusable.focus === 'function') {
        firstFocusable.focus({ preventScroll: true });
      }
    } else {
      document.body.style.overflow = '';
      if (lastOpener && typeof lastOpener.focus === 'function' && document.contains(lastOpener)) {
        lastOpener.focus({ preventScroll: true });
      }
      lastOpener = null;
    }
  };

  document.addEventListener('click', (evt) => {
    const opener = evt.target.closest('[data-drawer-open]');
    if (opener) {
      evt.preventDefault();
      setOpen(true, opener);
      return;
    }

    const closer = evt.target.closest('[data-drawer-close]');
    if (closer && isOpen) {
      evt.preventDefault();
      setOpen(false);
    }
  });

  if (backdrop) {
    backdrop.addEventListener('click', () => {
      if (isOpen) setOpen(false);
    });
  }

  document.addEventListener('keydown', (evt) => {
    if (evt.key === 'Escape' && isOpen) {
      setOpen(false);
    }
  });

  // Workout-to-attack prototype hook: closing the drawer after a successful set log
  // triggers a celebratory strike against the arena boss.
  document.body.addEventListener('htmx:afterRequest', (evt) => {
    const elt = evt.detail?.elt;
    if (elt?.id === 'log-set-form' && evt.detail?.successful) {
      if (isOpen) setOpen(false);
      window.setTimeout(() => {
        const cosmetic = window.ArenaStage?.getCosmetic?.() || 'default_strike';
        document.body.dispatchEvent(
          new CustomEvent('arena:action', {
            detail: { type: 'hit', cosmetic, actor: 'YOU' },
            bubbles: true,
          }),
        );
      }, 220);
    }
  });
}
