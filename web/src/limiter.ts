// One safety limiter per audio context: menu sounds and music all play through it, so no mix of them can ever
// jump out loud (headphones). The engine sound has its own limiter inside its worklet (audio.ts).
const limiters = new WeakMap<BaseAudioContext, AudioNode>();

export function safeOut(ctx: BaseAudioContext): AudioNode {
  let node = limiters.get(ctx);
  if (!node) {
    const c = ctx.createDynamicsCompressor();
    c.threshold.value = -14;
    c.knee.value = 4;
    c.ratio.value = 20;
    c.attack.value = 0.002;
    c.release.value = 0.25;
    c.connect(ctx.destination);
    limiters.set(ctx, c);
    node = c;
  }
  return node;
}
