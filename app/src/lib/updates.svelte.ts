/* New versions of TracerForge itself. `tracers.svelte.ts` is about the tracers. */
import { listen } from '@tauri-apps/api/event';
import * as api from './api.ts';
import type { Release, UpdateMemo } from './api.ts';
import type { Session } from './session.ts';

const DELAY = 5000;
const HOUR = 3600 * 1000;
const DAY = 24 * HOUR;

type Phase = 'nothing' | 'available' | 'downloading' | 'ready' | 'failed' | 'updated';

export class AppUpdater {
  version = $state('');
  /** Whether updates can be looked for at all. */
  canLook = $state(false);
  /** A copy that the installer did not make only tells that there is something new. */
  isInstalled = $state(false);
  ownNotes = $state.raw<string[]>([]);
  choices = $state<UpdateMemo>({
    looks: true,
    when: 'ask',
    looked: 0,
    found: '',
    skipped: '',
    seen: '',
  });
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
  #isBusy: () => boolean;
  #session: () => Session;

  hasNew = $derived(this.phase !== 'nothing' && this.phase !== 'updated');

  constructor(isBusy: () => boolean, session: () => Session) {
    this.#isBusy = isBusy;
    this.#session = session;
  }

  async start() {
    const about = await api.about();
    this.version = about.version;
    this.canLook = about.canLook;
    this.isInstalled = about.isInstalled;
    this.ownNotes = about.notes;
    this.choices = about.memo;
    if (about.isUpdated) this.phase = 'updated';
    void listen<number>('update', ({ payload }) => (this.done = payload));
    if (!this.canLook) return;
    const look = (isDue: boolean) => {
      if (this.choices.looks && isDue) void this.look(false);
    };
    const isDue = () => Date.now() - this.choices.looked > DAY;
    setTimeout(() => look(about.isKnown || isDue()), DELAY);
    // The program can be open for days.
    setInterval(() => look(isDue()), HOUR);
  }

  async choose(choices: Partial<UpdateMemo>) {
    Object.assign(this.choices, choices);
    if (choices.when && this.phase === 'ready') this.isForLater = choices.when === 'close';
    try {
      await api.saveMemo($state.snapshot(this.choices));
    } catch {
      // It counts until the program ends, which is better than no update.
    }
  }

  async look(isAsked: boolean) {
    if (this.isLooking || this.phase === 'downloading') return;
    this.isLooking = true;
    this.answer = '';
    try {
      const release = await api.lookForUpdate();
      await this.choose({ looked: Date.now(), found: release?.version ?? '' });
      if (!release) this.answer = 'This is the newest version.';
      else if (isAsked || release.version !== this.choices.skipped) await this.#offer(release);
    } catch {
      if (isAsked) this.answer = 'GitHub could not be reached, or its answer was wrong. Try again later.';
    }
    this.isLooking = false;
  }

  async #offer(release: Release) {
    if (this.phase === 'ready' && this.release?.version === release.version) return;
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
      // Somebody can have skipped it by now.
      if (this.phase !== 'downloading') return;
      this.phase = 'ready';
      this.isForLater ||= this.choices.when === 'close';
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
    if (this.#isBusy()) {
      this.isAfterJobs = true;
      return;
    }
    this.isAfterJobs = false;
    try {
      await api.installUpdate(this.#session());
    } catch (error) {
      this.error = String(error);
      this.phase = 'failed';
    }
  }

  later() {
    this.isAfterJobs = false;
    this.isForLater = this.isInstalled && ['downloading', 'ready'].includes(this.phase);
    this.isHidden = !this.isForLater;
  }

  /** Whether closing the window installs an update. */
  get installsAtEnd() {
    return (this.isForLater || this.isAfterJobs) && this.phase === 'ready';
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
