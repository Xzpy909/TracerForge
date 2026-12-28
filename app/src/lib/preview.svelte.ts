/* Fetches pictures for the preview. Only the newest request counts. */
import { previewFrame, previewOpen } from './api.ts';

export interface PreviewRequest {
  path: string;
  script: string;
  frame: number;
  /** The same moment in the filtered video. */
  filteredFrame: number;
  /** Which of the two pictures to show. */
  needs: { source: boolean; filtered: boolean };
}

export class Previewer {
  source = $state.raw<ImageData | null>(null);
  filtered = $state.raw<ImageData | null>(null);
  error = $state('');
  isBusy = $state(false);
  /** The file that the pictures belong to. */
  path = $state('');

  #next: PreviewRequest | null = null;
  #script = '';
  #sourceKey = '';
  #filteredKey = '';

  show(request: PreviewRequest) {
    this.#next = request;
    if (!this.isBusy) void this.#work();
  }

  /** Starts the script anew at the next request. */
  forget() {
    this.#script = '';
    this.#sourceKey = '';
    this.#filteredKey = '';
  }

  async #work() {
    this.isBusy = true;
    while (this.#next) {
      const request = this.#next;
      this.#next = null;
      try {
        await this.#load(request);
        this.error = '';
      } catch (error) {
        this.#script = '';
        // With a newer request on the way, this one does not matter.
        if (!this.#next) this.error = String(error);
      }
    }
    this.isBusy = false;
  }

  async #load({ path, script, frame, filteredFrame, needs }: PreviewRequest) {
    if (script !== this.#script) {
      await previewOpen(script);
      this.#script = script;
    }
    const sourceKey = `${path}\n${frame}`;
    const filteredKey = `${script}\n${filteredFrame}`;
    const isNewSource = needs.source && sourceKey !== this.#sourceKey;
    const isNewFiltered = needs.filtered && filteredKey !== this.#filteredKey;
    const source = isNewSource ? await previewFrame(1, frame) : this.source;
    const filtered = isNewFiltered ? await previewFrame(0, filteredFrame) : this.filtered;
    // Both change at once, or they would not fit each other.
    if (isNewSource) {
      this.source = source;
      this.#sourceKey = sourceKey;
    }
    if (isNewFiltered) {
      this.filtered = filtered;
      this.#filteredKey = filteredKey;
    }
    this.path = path;
  }
}
