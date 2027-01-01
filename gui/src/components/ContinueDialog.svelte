<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * Continues a window's work in a new window of another CLI: first what would
   * be handed over and to whom, then, once the window is open, whether its CLI
   * received it. Nothing is opened before the user presses the button, and the
   * place sent is the one shown here.
   */
  import { tick } from 'svelte';

  import { commandFailureLine, commandRejectionCode } from '../command-failure-model';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { ContinueRequest } from '../ipc/continue-client';
  import type { TranscriptPlaceReply } from '../ipc/session-boundary';
  import { launchPromptBlock, type ProfileBlock } from '../profile/launch-profile-choices';
  import {
    receiptText,
    requestRefusal,
    TRANSCRIPT_CHANGED_CODE,
    type Receipt,
  } from '../session/continue-model';
  import type { WindowEntry } from '../stores/window-registry';
  import { buttons, continuing, describeOperationFailure, forms } from '../ui-messages';
  import type { ProfileOption } from './add-window-dialog-types';
  import FolderField from './FolderField.svelte';
  import FormNotice from './FormNotice.svelte';
  import HandedPlace from './HandedPlace.svelte';
  import Icon from './Icon.svelte';
  import ModalDialog from './ModalDialog.svelte';
  import ProfileChoiceList from './ProfileChoiceList.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let isOpen: boolean = false;
  /** The window whose work goes on, as it was when the dialog was opened. */
  export let source: Pick<WindowEntry, 'windowId' | 'displayName' | 'cwd'> | null;
  /** The launch profiles to offer, in the order they are shown. */
  export let profileOptions: ProfileOption[];
  /** Why the launch profiles may not be all there, `null` when they are. */
  export let profileWarning: UiText | DisplayLine | null = null;
  /** Asks where the source's transcript is, and whether the CLI of `profile` can be handed it. */
  export let askPlace: (windowId: string, profile: string | null) => Promise<TranscriptPlaceReply>;
  /**
   * Opens the window and sets `receipt`; rejects with the daemon's reason when
   * nothing was opened, which leaves the dialog open.
   */
  export let onOpen: (request: ContinueRequest) => Promise<void>;
  /** The window opened from here, `null` until one is. */
  export let receipt: Receipt | null = null;
  /** Runs the native folder picker, `null` when the user cancels. */
  export let pickFolder: () => Promise<string | null>;
  /** Closes the dialog and goes to the window of that id. */
  export let onGoToWindow: (windowId: string) => void;
  /** The parent closes the dialog. */
  export let onClose: () => void;

  /** What is known here of the place: nothing yet, what the daemon told, or why it told nothing. */
  type PlaceState =
    | { kind: 'asking' }
    | { kind: 'told'; reply: TranscriptPlaceReply }
    | { kind: 'failed'; line: UiText };

  instanceCount += 1;
  const formId = `continue-dialog-${instanceCount}`;
  const cliErrorId = `${formId}-cli-error`;
  const requestId = `${formId}-request`;
  const requestHelpId = `${formId}-request-help`;
  const requestErrorId = `${formId}-request-error`;
  const blockId = `${formId}-block`;
  const receiptId = `${formId}-receipt`;

  let profile = '';
  let cwd = '';
  let request = '';
  let place: PlaceState = { kind: 'asking' };
  let hasChanged = false;
  let cliError: UiText | null = null;
  let requestError: UiText | null = null;
  let formError: UiText | null = null;
  let isSubmitting = false;

  let cliList: HTMLElement | null = null;
  let placeRegion: { focus: () => void } | undefined;
  let requestField: HTMLTextAreaElement | null = null;
  let goButton: HTMLButtonElement | null = null;

  // Bumped by every opening and closing, so an answer that outlives its dialog
  // cannot write into the one opened after it.
  let attempt = 0;
  // Bumped by every question, so only the answer to the last one is shown.
  let asked = 0;

  let wasOpen = false;
  $: if (isOpen !== wasOpen) {
    wasOpen = isOpen;
    attempt += 1;
    if (isOpen && source !== null) {
      begin(source);
    }
  }

  function begin(from: NonNullable<typeof source>): void {
    profile = '';
    cwd = from.cwd;
    request = '';
    hasChanged = false;
    cliError = null;
    requestError = null;
    formError = null;
    isSubmitting = false;
    void lookUp();
  }

  /** Asks for the place anew; what was shown before is no longer what would be handed over. */
  async function lookUp(): Promise<void> {
    if (source === null) {
      return;
    }
    asked += 1;
    const current = asked;
    place = { kind: 'asking' };
    let next: PlaceState;
    try {
      const reply = await askPlace(source.windowId, profile === '' ? null : profile);
      next = { kind: 'told', reply };
    } catch (error) {
      next = {
        kind: 'failed',
        line: commandFailureLine(error, () =>
          describeOperationFailure(continuing.placeFailed, error)
        ),
      };
    }
    if (current === asked) {
      place = next;
    }
  }

  function chooseProfile(id: string): void {
    profile = id;
    cliError = null;
    formError = null;
    void lookUp();
  }

  function blockOf(id: string): ProfileBlock | null {
    return launchPromptBlock(profileOptions, id);
  }

  function changeFolder(value: string): void {
    cwd = value;
  }

  async function browse(): Promise<void> {
    const current = attempt;
    const path = await pickFolder();
    if (path !== null && current === attempt) {
      cwd = path;
    }
  }

  $: chosen = profileOptions.find(({ id }) => id === profile);

  let block: UiText | null;
  $: block =
    place.kind === 'asking'
      ? continuing.readingPlace
      : place.kind === 'failed'
        ? place.line
        : place.reply.block === null
          ? null
          : continuing.blocks[place.reply.block];

  async function handleSubmit(): Promise<void> {
    if (isSubmitting || source === null || receipt !== null) {
      return;
    }
    cliError = profile === '' ? continuing.chooseCli : null;
    requestError = requestRefusal(request);
    formError = null;
    if (cliError !== null) {
      cliList?.querySelector<HTMLInputElement>('input[type="radio"]:not(:disabled)')?.focus();
      return;
    }
    if (requestError !== null) {
      requestField?.focus();
      return;
    }
    if (place.kind !== 'told' || place.reply.block !== null) {
      return;
    }
    const current = attempt;
    isSubmitting = true;
    hasChanged = false;
    try {
      await onOpen({
        windowId: source.windowId,
        profile,
        cwd,
        request,
        seen: place.reply.place,
      });
    } catch (error) {
      if (current === attempt) {
        await showRefusal(error);
      }
      return;
    } finally {
      if (current === attempt) {
        isSubmitting = false;
      }
    }
    if (current === attempt) {
      await tick();
      goButton?.focus();
    }
  }

  async function showRefusal(error: unknown): Promise<void> {
    if (commandRejectionCode(error) !== TRANSCRIPT_CHANGED_CODE) {
      formError = commandFailureLine(error, () =>
        describeOperationFailure(continuing.openFailed, error)
      );
      return;
    }
    const current = attempt;
    hasChanged = true;
    await lookUp();
    await tick();
    if (current === attempt) {
      placeRegion?.focus();
    }
  }

  $: told = receipt === null ? null : receiptText(receipt);
  $: canGo = receipt?.outcome.kind === 'unconfirmed' || receipt?.outcome.kind === 'received';
  let title: UiText | null;
  $: title =
    source === null
      ? null
      : receipt === null
        ? continuing.title(source.displayName)
        : continuing.resultTitle(source.displayName);
</script>

<ModalDialog {isOpen} {title} size="form" subject={source?.windowId ?? null} onCancel={onClose}>
  {#if receipt !== null && told !== null}
    <div class="continue-dialog__receipt" id={receiptId} role="status" data-testid="receipt">
      <Icon
        name={receipt.outcome.kind === 'received'
          ? 'circle-check'
          : receipt.outcome.kind === 'unconfirmed'
            ? 'info'
            : 'circle-exclamation-point'}
      />
      <div>
        <p class="continue-dialog__receipt-heading">{told.heading}</p>
        <p>{told.text}</p>
      </div>
    </div>
  {:else if source !== null}
    <form id={formId} class="dialog-content" on:submit|preventDefault={handleSubmit}>
      <p class="continue-dialog__intro">{continuing.intro(source.displayName)}</p>
      {#if profileWarning !== null}
        <FormNotice text={profileWarning} />
      {/if}

      <div class="dialog-field" bind:this={cliList}>
        <ProfileChoiceList
          {profileOptions}
          profileValue={profile}
          onProfileChange={chooseProfile}
          customLabel={null}
          legend={continuing.cliLegend}
          {blockOf}
        />
        {#if chosen !== undefined}
          <p class="continue-dialog__command">
            {forms.profileSummaryCommandLabel}
            {#if chosen.displayCommand === ''}
              {forms.profileSummaryCommandUnavailable}
            {:else}
              <code>{chosen.displayCommand}</code>
            {/if}
          </p>
        {/if}
        {#if cliError !== null}
          <span class="field-error" id={cliErrorId} role="alert">
            <Icon name="circle-exclamation-point" size="sm" />
            <span>{cliError}</span>
          </span>
        {/if}
      </div>

      <HandedPlace
        bind:this={placeRegion}
        place={place.kind === 'told' ? place.reply.place : null}
        {block}
        isAsking={place.kind === 'asking'}
        {hasChanged}
        {blockId}
        onCheckAgain={() => void lookUp()}
      />

      <FolderField
        value={cwd}
        onChange={changeFolder}
        onBrowse={() => void browse()}
        help={continuing.folderHelp(source.displayName)}
      />

      <div class="dialog-field">
        <label class="dialog-label" for={requestId}>{continuing.requestLabel}</label>
        <textarea
          id={requestId}
          class="dialog-input continue-dialog__request"
          rows="3"
          spellcheck="false"
          placeholder={continuing.requestPlaceholder}
          aria-invalid={requestError === null ? undefined : 'true'}
          aria-describedby={requestError === null
            ? requestHelpId
            : `${requestErrorId} ${requestHelpId}`}
          bind:this={requestField}
          bind:value={request}></textarea>
        {#if requestError !== null}
          <span class="field-error" id={requestErrorId} role="alert">
            <Icon name="circle-exclamation-point" size="sm" />
            <span>{requestError}</span>
          </span>
        {/if}
        <span class="form-help" id={requestHelpId}>{continuing.requestHelp}</span>
      </div>

      {#if formError !== null}
        <div class="form-error" role="alert">{formError}</div>
      {/if}
    </form>
  {/if}
  <svelte:fragment slot="actions">
    {#if receipt !== null}
      {@const opened = receipt}
      <button type="button" class="btn btn-secondary" on:click={onClose}>{continuing.close}</button>
      {#if canGo}
        <button
          type="button"
          class="btn btn-primary"
          aria-describedby={receiptId}
          bind:this={goButton}
          on:click={() => onGoToWindow(opened.windowId)}
        >
          {continuing.goToWindow}
        </button>
      {/if}
    {:else}
      <!-- Once it is sent, closing the dialog does not take it back. -->
      <button type="button" class="btn btn-secondary" on:click={onClose}>
        {isSubmitting ? continuing.close : buttons.cancel}
      </button>
      <button
        type="submit"
        form={formId}
        class="btn btn-primary"
        aria-disabled={isSubmitting || block !== null ? 'true' : undefined}
        aria-describedby={block === null ? undefined : blockId}
      >
        {isSubmitting ? continuing.opening : continuing.openButton}
      </button>
    {/if}
  </svelte:fragment>
</ModalDialog>

<style>
  .continue-dialog__intro,
  .continue-dialog__receipt p {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading);
    overflow-wrap: anywhere;
  }

  .continue-dialog__command {
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }

  .continue-dialog__command code {
    font-family: var(--font-mono);
    color: var(--fg-default);
    white-space: pre-wrap;
  }

  .continue-dialog__request {
    resize: vertical;
  }

  .continue-dialog__receipt {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
  }

  .continue-dialog__receipt-heading {
    font-weight: var(--weight-semibold);
  }
</style>
