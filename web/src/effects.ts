/** Hiding the interface: on request, and by itself while someone is watching. */

import { isInteractiveShortcutTarget } from "./keyboard";

export function initUiChrome() {
  const shell = document.querySelector<HTMLElement>(".app-shell");
  const hideButton = document.querySelector<HTMLButtonElement>("#hide-ui");

  if (!shell || !hideButton) {
    return () => {};
  }

  const label = hideButton.querySelector("[data-label]") ?? hideButton;
  let hidden = false;

  const toggle = () => {
    hidden = !hidden;
    shell.classList.toggle("ui-hidden", hidden);
    label.textContent = hidden ? "Show UI" : "Hide UI";
    hideButton.setAttribute("aria-pressed", String(hidden));
  };

  const handleKey = (event: KeyboardEvent) => {
    if (
      event.key.toLowerCase() !== "h" ||
      event.metaKey ||
      event.ctrlKey ||
      event.altKey ||
      isInteractiveShortcutTarget(event.target) ||
      isInteractiveShortcutTarget(document.activeElement)
    ) {
      return;
    }

    toggle();
    event.preventDefault();
  };

  hideButton.addEventListener("click", toggle);
  window.addEventListener("keydown", handleKey);
  return () => {
    hideButton.removeEventListener("click", toggle);
    window.removeEventListener("keydown", handleKey);
  };
}

/**
 * Fade the interface out after `delayMs` without input, while `watching()`.
 *
 * Never hides around keyboard focus: someone tabbing through the controls would
 * lose their place.
 */
export function initIdleFade(shell: HTMLElement, watching: () => boolean, delayMs = 3500) {
  let timer = 0;

  const rest = () => {
    const focused = document.activeElement;
    const busy = focused !== null && focused !== document.body && shell.contains(focused);

    if (watching() && !busy) {
      shell.classList.add("is-idle");
    }
  };

  const wake = () => {
    shell.classList.remove("is-idle");
    window.clearTimeout(timer);
    timer = window.setTimeout(rest, delayMs);
  };

  const events = ["pointermove", "pointerdown", "keydown", "wheel", "focusin"] as const;
  events.forEach((name) => window.addEventListener(name, wake, { passive: true }));
  wake();
  return () => {
    window.clearTimeout(timer);
    events.forEach((name) => window.removeEventListener(name, wake));
  };
}
