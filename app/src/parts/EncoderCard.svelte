<script lang="ts">
  import { app } from '../lib/app.svelte.ts';
  import {
    ENCODER_NAMES,
    allOptions,
    isChanged,
    isVisible,
    mainOptions,
    valueOf,
  } from '../lib/encoders.ts';
  import { type MenuItem, grouped } from '../lib/menu.ts';
  import { hasSameValues } from '../lib/presets.ts';
  import type { Project } from '../lib/project.svelte.ts';
  import Icon from './Icon.svelte';
  import OptionField from './OptionField.svelte';

  let { project }: { project: Project } = $props();

  /** The one that was chosen, or else one with the same values. */
  const profile = $derived(
    app.profiles.find(({ id }) => id === project.profile) ??
      app.profiles.find(
        ({ encoder, values }) =>
          encoder === project.encoder && hasSameValues(values, project.values),
      ),
  );
  const options = $derived(
    mainOptions(project.encoder).filter((option) =>
      isVisible(project.encoder, project.values, option),
    ),
  );
  const changes = $derived(
    allOptions(project.encoder).filter((option) =>
      isChanged(project.encoder, project.values, option),
    ).length,
  );
  const isEdited = $derived(
    profile &&
      allOptions(project.encoder).some(
        (option) =>
          valueOf(project.encoder, project.values, option) !==
          valueOf(project.encoder, profile.values, option),
      ),
  );

  const items = (): MenuItem[] => [
    ...grouped(
      app.profiles.map((other) => ({
        path: other.group ? [other.group] : [],
        item: {
          text: other.name,
          isTicked: other === profile,
          run: () => app.pickProfile(other),
        },
      })),
    ),
    { text: 'Save current', hasLine: true, run: () => app.keep('profiles') },
    { text: 'Edit profiles', run: () => (app.dialog = { name: 'entries', list: 'profiles' }) },
  ];
</script>

<section class="card">
  <button class="profile" onclick={(event) => app.showMenu(event, items)}>
    <span class="muted">{profile ? profile.group : ENCODER_NAMES[project.encoder]}</span>
    <b class="cut grow">{profile?.name ?? 'Custom'}</b>
    <span class="muted">{isEdited ? 'Changed' : ''}</span>
    <Icon name="down" size={13} />
  </button>
  {#each options as option (option.key)}
    <div class="row">
      <span class="cut label" title={option.option}>{option.label}</span>
      <OptionField {project} {option} hasSlider />
    </div>
  {/each}
  <footer>
    <button class="link" onclick={() => (app.dialog = { name: 'options', onlyChanged: false })}>
      Options
    </button>
    <button class="link" onclick={() => (app.dialog = { name: 'options', onlyChanged: true })}>
      {changes}
      {changes === 1 ? 'setting' : 'settings'} changed
    </button>
  </footer>
</section>

<style>
  .profile {
    display: flex;
    width: 100%;
    align-items: center;
    padding: 6px 9px;
    margin-bottom: 6px;
    background: var(--field);
    gap: 8px;
    text-align: left;
  }

  .label {
    color: var(--soft);
  }

  footer {
    display: flex;
    justify-content: space-between;
    margin-top: 5px;
  }
</style>
