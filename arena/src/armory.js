import { ARMORS, SHIELDS, WEAPONS } from './config.js';
import { COSMETICS } from './cosmetics.js';

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  '[tabindex]:not([tabindex="-1"])',
].join(', ');

const COSMETIC_ICONS = {
  default_strike: '/assets/arena/ui_icon_sword.png',
  thunder_strike: '/assets/arena/ui_icon_gem.png',
  crimson_slash: '/assets/arena/ui_icon_flame.png',
  frost_shatter: '/assets/arena/ui_icon_shield.png',
  void_rift: '/assets/arena/ui_icon_trophy.png',
};

const CATALOGS = {
  armor: ARMORS,
  weapon: WEAPONS,
  shield: SHIELDS,
  cosmetic: COSMETICS,
};

const SLOT_TYPES = ['armor', 'weapon', 'shield', 'cosmetic'];

export function mountArmory() {
  const drawer = document.getElementById('armory-drawer');
  if (!drawer || drawer.dataset.armoryBound) return;
  drawer.dataset.armoryBound = '1';

  const backdrop = document.getElementById('armory-drawer-backdrop');
  const getOpeners = () => Array.from(document.querySelectorAll('[data-armory-open]'));

  let isOpen = drawer.classList.contains('is-open');
  let lastOpener = null;

  const syncUI = (eqArg) => {
    const eq = eqArg || window.ArenaStage?.getEquipment?.();
    if (!eq) return;

    SLOT_TYPES.forEach((slot) => {
      const id = eq[slot];
      const item = CATALOGS[slot]?.[id];
      drawer.querySelectorAll(`[data-equip-slot="${slot}"]`).forEach((slotEl) => {
        if (item) {
          const img = slotEl.querySelector('img');
          const icon = item.icon || (slot === 'cosmetic' ? COSMETIC_ICONS[id] : null);
          if (img && icon) {
            img.src = icon;
            img.alt = item.label || id;
          }
          const label = slotEl.querySelector('[data-equip-label]');
          if (label && item.label) {
            label.textContent = item.label;
          }
        }
      });
    });

    drawer.querySelectorAll('[data-equip-type][data-equip-id]').forEach((btn) => {
      const type = btn.dataset.equipType;
      const id = btn.dataset.equipId;
      const isEquipped = eq[type] === id;
      btn.classList.toggle('is-equipped', isEquipped);
      btn.setAttribute('aria-pressed', String(isEquipped));
    });

    if (eq.cosmetic) {
      document.querySelectorAll('[data-arena-cosmetic]').forEach((select) => {
        if (select.value !== eq.cosmetic) {
          select.value = eq.cosmetic;
        }
      });
    }
  };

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
      syncUI();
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
    const opener = evt.target.closest('[data-armory-open]');
    if (opener) {
      evt.preventDefault();
      setOpen(true, opener);
      return;
    }

    const closer = evt.target.closest('[data-armory-close]');
    if (closer && isOpen) {
      evt.preventDefault();
      setOpen(false);
    }
  });

  drawer.addEventListener('click', (evt) => {
    const equipBtn = evt.target.closest('[data-equip-type][data-equip-id]');
    if (!equipBtn || !drawer.contains(equipBtn)) return;
    const type = equipBtn.dataset.equipType;
    const id = equipBtn.dataset.equipId;
    if (!type || !id || !(type in CATALOGS) || !(id in CATALOGS[type])) return;
    equipBtn.dispatchEvent(
      new CustomEvent('arena:equip', {
        detail: { [type]: id },
        bubbles: true,
      }),
    );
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

  const unsubscribe = window.ArenaStage?.onEquipChange?.(syncUI);
  syncUI();

  if (import.meta.hot && typeof unsubscribe === 'function') {
    import.meta.hot.dispose(unsubscribe);
  }
}
