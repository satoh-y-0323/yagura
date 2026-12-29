<script lang="ts">
  /**
   * What More options holds that is not at its default, told beside the control
   * that leads there, so nothing is sent unseen.
   */
  import type { UiText } from '../display/ui-text';
  import type { SetOption } from '../profile/more-options';
  import { forms } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let options: readonly SetOption[];

  const LABELS: Readonly<Record<SetOption['key'], UiText>> = {
    role: forms.roleLabel,
    model: forms.modelLabel,
    effort: forms.effortLabel,
    name: forms.nameLabel,
    detection: forms.detectionShortLabel,
  };
</script>

<span class="held">
  {#each options as option (option.key)}
    <span class="held__item">
      <span class="held__label">{LABELS[option.key]}</span>
      <bdi class="held__value">{option.value}</bdi>
    </span>
  {/each}
</span>

<style>
  .held {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--space-3);
    min-width: 0;
    font-size: var(--text-sm);
  }

  .held__item {
    display: flex;
    gap: var(--space-1);
    min-width: 0;
    max-width: 100%;
  }

  .held__label {
    flex: 0 0 auto;
    color: var(--fg-muted);
  }

  .held__value {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
