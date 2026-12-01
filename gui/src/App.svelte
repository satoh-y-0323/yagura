<script lang="ts">
  import AppShell from './shell/AppShell.svelte';
  import { keepFocus } from './components/focus-keeper';

  keepFocus();
</script>

<AppShell />
