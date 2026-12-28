/* New versions of TracerForge itself. `tracers.svelte.ts` is about the tracers. */
import { listen } from '@tauri-apps/api/event';
import * as api from './api.ts';
import type { Release, UpdateChoices } from './api.ts';

const DELAY = 5000;
const DAY = 24 * 3600 * 1000;

type Phase = 'nothing' | 'available' | 'downloading' | 'ready' | 'failed' | 'updated';

export class AppUpdater {
  version = $state('');
  /** A copy that the installer did not make only tells that there is something new. */
  isInstalled = $state(false);
  ownNotes = $state.raw<string[]>([]);
  choices = $state<UpdateChoices>({ looks: true, when: 'ask', looked: 0, skipped: '' });
  phase = $state<Phase>('nothing');
  release = $state.raw<Release | null>(null);
  /** The part of the download that is there, from 0 to 1. */
  done = $state(0);
  error = $state('');
  isLooking = $state(false);
  /** The answer when the user asked for updates and there is none. */
  answer = $state('');
  isHidden = $state(false);
  /** Install it when the last job is finished. */
  isAfterJobs = $state(false);
  /** Install it when the window is closed. */
  isForLater = $state(false);
  #isWanted = false;
  #hasJob: () => boolean;

  hasNew = $derived(this.phase !== 'nothing' && this.phase !== 'updated');

  constructor(hasJob: () => boolean) {
    this.#hasJob = hasJob;
  }

  async start() {
    const about = await api.about();
    this.version = about.version;
    this.isInstalled = about.isInstalled;
    this.ownNotes = about.notes;
    this.choices = about.choices;
    if (about.isUpdated) this.phase = 'updated';
    void listen<number>('update', ({ payload }) => (this.done = payload));
    setTimeout(() => {
      if (this.choices.looks && Date.now() - this.choices.looked > DAY) void this.look(false);
    }, DELAY);
  }

  async choose(choices: Partial<UpdateChoices>) {
    Object.assign(this.choices, choices);
    await api.saveUpdateChoices($state.snapshot(this.choices));
  }

  async look(isAsked: boolean) {
    if (this.isLooking || this.phase === 'downloading') return;
    this.isLooking = true;
    this.answer = '';
    try {
      const release = await api.lookForUpdate();
      await this.choose({ looked: Date.now() });
      if (!release) this.answer = 'This is the newest version.';
      else if (isAsked || release.version !== this.choices.skipped) await this.#offer(release);
    } catch {
      if (isAsked) this.answer = 'GitHub could not be reached, or its answer was wrong. Try again later.';
    }
    this.isLooking = false;
  }

  async #offer(release: Release) {
    this.release = release;
    this.isHidden = false;
    this.phase = 'available';
    if (this.isInstalled && this.choices.when !== 'tell') await this.#download();
  }

  async #download() {
    this.phase = 'downloading';
    this.done = 0;
    try {
      await api.downloadUpdate();
      this.phase = 'ready';
      if (this.#isWanted) await this.go();
    } catch (error) {
      this.error = String(error);
      this.phase = 'failed';
    }
    this.#isWanted = false;
  }

  /** Updates, or does what comes before that. */
  async go() {
    if (!this.isInstalled) return api.openReleasePage();
    if (this.phase === 'available' || this.phase === 'failed') {
      this.#isWanted = true;
      return this.#download();
    }
    if (this.phase !== 'ready') return;
    if (this.#hasJob()) {
      this.isAfterJobs = true;
      return;
    }
    try {
      await api.installUpdate();
    } catch (error) {
      this.error = String(error);
      this.phase = 'failed';
    }
  }

  later() {
    this.isAfterJobs = false;
    this.isForLater = this.isInstalled;
    this.isHidden = !this.isInstalled;
  }

  skip() {
    void this.choose({ skipped: this.release?.version ?? '' });
    this.isAfterJobs = false;
    this.isForLater = false;
    this.phase = 'nothing';
  }

  hide() {
    if (this.phase === 'updated') this.phase = 'nothing';
    else this.isHidden = true;
  }
}
