<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * yagura's mark, large and faint, as the ground of the first screen. It is
   * decoration: nothing reads it out and no press reaches it. It fills the box
   * it is put in from the bottom right corner, and its light never reaches past
   * the left edge of the mark.
   */
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** Whether its lamp is on: only while it is the user's turn to open a window. */
  export let isLit: boolean;

  instanceCount += 1;
  const lightId = `watchtower-light-${String(instanceCount)}`;
</script>

<!-- The shapes are those of the application's small icon. -->
<svg
  class="watchtower"
  class:is-lit={isLit}
  viewBox="5 7.5 52.5 45.5"
  preserveAspectRatio="xMaxYMax meet"
  aria-hidden="true"
  focusable="false"
>
  <defs>
    <radialGradient id={lightId}>
      <stop class="watchtower__light-near" offset="0" />
      <stop class="watchtower__light-far" offset="1" />
    </radialGradient>
  </defs>
  <circle class="watchtower__light" cx="39.5" cy="20.5" r="34.5" fill={`url(#${lightId})`} />
  <g class="watchtower__frame">
    <path d="M10 22 L30 35 L10 48" stroke-width="10" />
    <rect x="28" y="10" width="27" height="21" rx="4" stroke-width="5" />
  </g>
  <rect class="watchtower__lamp" x="36" y="17" width="7" height="7" />
</svg>

<style>
  .watchtower {
    display: block;
    width: 100%;
    height: 100%;
    overflow: visible;
    pointer-events: none;
  }

  .watchtower__light-near {
    stop-color: var(--lamp-weak);
  }

  .watchtower__light-far {
    stop-color: var(--lamp-weak);
    stop-opacity: 0;
  }

  .watchtower__light {
    opacity: 0;
    transition: opacity var(--dur-move) var(--ease-out);
  }

  .watchtower__frame {
    fill: none;
    stroke: var(--bg-control);
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .watchtower__lamp {
    fill: var(--bg-control-strong);
    transition: fill var(--dur-move) var(--ease-out);
  }

  .is-lit .watchtower__light {
    opacity: 1;
  }

  .is-lit .watchtower__lamp {
    fill: var(--lamp);
  }
</style>
