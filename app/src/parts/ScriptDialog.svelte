<script lang="ts">
  import type { Project } from '../lib/project.svelte.ts';
  import Dialog from './Dialog.svelte';

  let { project }: { project: Project } = $props();
</script>

<Dialog title="VapourSynth script" width="860px">
  <pre class="mono selectable">{project.script}</pre>
</Dialog>

<style>
  pre {
    overflow: auto;
    margin: 0;
    padding: 14px;
    line-height: 20px;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
</style>
