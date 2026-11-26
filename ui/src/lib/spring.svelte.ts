// Physical spring (mass 1). Stiffness ~380 / damping ~30 gives a damping
// ratio of ~0.77: fast, with a slight overshoot — the "Midnight Pill" feel.

const reducedMotion =
  typeof matchMedia !== "undefined" && matchMedia("(prefers-reduced-motion: reduce)").matches;

export class Spring {
  current = $state(0);
  #target = 0;
  #velocity = 0;
  #raf = 0;
  #last = 0;

  constructor(
    initial: number,
    private stiffness = 380,
    private damping = 30,
  ) {
    this.current = initial;
    this.#target = initial;
  }

  get target() {
    return this.#target;
  }

  set(target: number) {
    this.#target = target;
    if (reducedMotion) {
      this.current = target;
      return;
    }
    if (!this.#raf) {
      this.#last = performance.now();
      this.#raf = requestAnimationFrame(this.#step);
    }
  }

  #step = (now: number) => {
    // Clamp dt so a stalled frame doesn't explode the simulation.
    const dt = Math.min((now - this.#last) / 1000, 1 / 30);
    this.#last = now;
    const substeps = 4;
    const h = dt / substeps;
    let x = this.current;
    for (let i = 0; i < substeps; i++) {
      const force = -this.stiffness * (x - this.#target) - this.damping * this.#velocity;
      this.#velocity += force * h;
      x += this.#velocity * h;
    }
    if (Math.abs(this.#velocity) < 0.02 && Math.abs(x - this.#target) < 0.05) {
      this.current = this.#target;
      this.#velocity = 0;
      this.#raf = 0;
      return;
    }
    this.current = x;
    this.#raf = requestAnimationFrame(this.#step);
  };
}
