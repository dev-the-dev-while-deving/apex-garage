// Parallel startup orchestration: overlaps renderer WASM + GPU setup with physics worker startup and stock car
// loading, applying the vehicle only after both the Game instance and stock vehicle JSON have resolved.

export interface BootStages<G> {
  /** Load renderer WASM and create the GPU-backed Game instance. */
  initRenderer: () => Promise<G>;
  /** Spawn workers synchronously so physics WASM begins loading immediately. */
  startWorkers: () => void;
  /** Request stock car data (and setup upgrades) from the physics worker. */
  loadCar: () => Promise<string>;
  /** Apply the resolved vehicle JSON to the resolved Game instance. */
  applyVehicle: (game: G, vehicle: string) => void;
  /** Reject and clear any pending worker requests if startup fails. */
  clearPending: (err: Error) => void;
}

export async function runBoot<G>(stages: BootStages<G>): Promise<{ game: G; vehicle: string }> {
  let rendererPromise: Promise<G> | null = null;
  let carPromise: Promise<string> | null = null;
  try {
    rendererPromise = stages.initRenderer();
    stages.startWorkers();
    carPromise = stages.loadCar();
    const [game, vehicle] = await Promise.all([rendererPromise, carPromise]);
    if (vehicle) stages.applyVehicle(game, vehicle);
    return { game, vehicle };
  } catch (err) {
    const error = err instanceof Error ? err : new Error(String(err));
    // Avoid unhandled rejections on whichever parallel branch is still in flight.
    rendererPromise?.catch(() => {});
    carPromise?.catch(() => {});
    stages.clearPending(error);
    throw error;
  }
}
