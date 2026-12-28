/* Which tracers are in use, and which an update would get. */
import { listen } from '@tauri-apps/api/event';
import * as api from './api.ts';
import type { Versions } from './api.ts';
import { newTracers } from './tracers.ts';

export class Updater {
  sources = $state<[string, string][]>([]);
  canUpdate = $state(false);
  versions = $state.raw<Versions>({});
  /** What an update would get. It is unknown until somebody looked. */
  latest = $state.raw<Versions | null>(null);
  doing = $state<'nothing' | 'checking' | 'building'>('nothing');
  error = $state('');
  isUpdated = $state(false);
  rebuilding = $state.raw<Versions>({});
  /** Why the tracers could not be built again after an update of TracerForge. */
  rebuildError = $state('');
  isRebuilding = $derived(Object.keys(this.rebuilding).length > 0);
  fresh = $derived(newTracers(this.sources, this.versions, this.latest));
  #onUpdate: () => Promise<void>;

  constructor(onUpdate: () => Promise<void>) {
    this.#onUpdate = onUpdate;
  }

  /** After an update of TracerForge, newer tracers are built again for it. */
  async start() {
    await listen('tracers', async () => {
      try {
        this.#show(await api.tracers());
        if (!this.isRebuilding) await this.#onUpdate();
      } catch (error) {
        this.error = String(error);
      }
    });
  }

  /** Shows what is in use, then looks for something newer. */
  async open() {
    if (this.doing !== 'nothing') return;
    this.error = '';
    this.isUpdated = false;
    try {
      this.#show(await api.tracers());
    } catch (error) {
      this.error = String(error);
      return;
    }
    if (this.canUpdate && !this.isRebuilding) await this.check();
  }

  async check() {
    if (this.doing !== 'nothing') return;
    this.doing = 'checking';
    this.error = '';
    this.isUpdated = false;
    this.latest = null;
    try {
      this.latest = await api.checkTracers(Object.fromEntries(this.sources));
    } catch (error) {
      this.error = String(error);
    }
    this.doing = 'nothing';
  }

  async update() {
    if (this.doing !== 'nothing') return;
    this.doing = 'building';
    this.error = '';
    try {
      this.#show(await api.updateTracers(Object.fromEntries(this.sources)));
      this.latest = this.versions;
      this.isUpdated = true;
      await this.#onUpdate();
    } catch (error) {
      this.error = String(error);
    }
    this.doing = 'nothing';
  }

  #show({ canUpdate, sources, versions, rebuilding, rebuildError }: api.Tracers) {
    this.canUpdate = canUpdate;
    this.sources = sources;
    this.versions = versions;
    this.rebuilding = rebuilding;
    this.rebuildError = rebuildError;
  }
}
