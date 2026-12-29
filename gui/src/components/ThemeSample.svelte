<script lang="ts">
  /**
   * What a theme looks like, small: the list on the left with a lit lamp in it,
   * and a terminal. Each palette in `palettes` colors an equal share, side by
   * side. It is a picture: assistive technology is told nothing of it, and its
   * lamp waits for nobody.
   */
  import type { Palette } from '../theme/palette';
  import { applyPalette } from '../theme/theme-apply';
  import { keepFocus } from './focus-keeper';
  import { themeOfPalette } from './terminal-theme';

  keepFocus();

  export let palettes: readonly Palette[];

  function painted(node: HTMLElement, palette: Palette): { update: (next: Palette) => void } {
    const paint = (next: Palette): void => {
      applyPalette(node, next);
      // The one terminal color that has no token: components read the text of the application.
      node.style.setProperty('--sample-terminal-text', themeOfPalette(next).foreground ?? '');
    };
    paint(palette);
    return { update: paint };
  }
</script>

<span class="theme-sample" aria-hidden="true">
  {#each palettes as palette, index (index)}
    <span class="theme-sample__screen" use:painted={palette}>
      <span class="theme-sample__list">
        <span class="theme-sample__lamp"></span>
        <span class="theme-sample__row"></span>
        <span class="theme-sample__row"></span>
      </span>
      <span class="theme-sample__terminal">
        <span class="theme-sample__line theme-sample__line--prompt"></span>
        <span class="theme-sample__line"></span>
        <span class="theme-sample__line theme-sample__line--good"></span>
        <span class="theme-sample__line theme-sample__line--bad"></span>
      </span>
    </span>
  {/each}
</span>

<style>
  .theme-sample {
    display: flex;
    height: var(--theme-sample-height);
    overflow: hidden;
    border-radius: var(--radius-sm);
    /* The colors are what the sample is for, so a system with colors of its own leaves them. */
    forced-color-adjust: none;
  }

  .theme-sample__screen {
    flex: 1 1 0;
    min-width: 0;
    display: grid;
    grid-template-columns: 2fr 3fr;
    gap: var(--space-2);
    padding: var(--space-2);
    background-color: var(--bg-chrome);
  }

  .theme-sample__list,
  .theme-sample__terminal {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
  }

  .theme-sample__lamp {
    height: var(--space-6);
    border-radius: var(--radius-sm);
    background-color: var(--lamp);
  }

  .theme-sample__row,
  .theme-sample__line {
    height: var(--space-1);
    border-radius: var(--radius-full);
  }

  .theme-sample__row {
    background-color: var(--fg-muted);
  }

  .theme-sample__row:last-child {
    width: 70%;
  }

  .theme-sample__terminal {
    padding: var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background-color: var(--bg-canvas);
  }

  .theme-sample__line {
    background-color: var(--sample-terminal-text);
  }

  .theme-sample__line--prompt {
    width: 50%;
    background-color: var(--term-ansi-blue);
  }

  .theme-sample__line--good {
    width: 80%;
    background-color: var(--term-ansi-green);
  }

  .theme-sample__line--bad {
    width: 40%;
    background-color: var(--term-ansi-red);
  }
</style>
