declare namespace __AdaptedExports {
  /** Exported memory */
  export const memory: WebAssembly.Memory;
  /**
   * assembly/index/maxBodies
   * @returns `i32`
   */
  export function maxBodies(): number;
  /**
   * assembly/index/stride
   * @returns `i32`
   */
  export function stride(): number;
  /**
   * assembly/index/dataPtr
   * @returns `usize`
   */
  export function dataPtr(): number;
  /**
   * assembly/index/clear
   */
  export function clear(): void;
  /**
   * assembly/index/bodyCount
   * @returns `i32`
   */
  export function bodyCount(): number;
  /**
   * assembly/index/alloc
   * @param eid `i32`
   * @param x `f32`
   * @param y `f32`
   * @param z `f32`
   * @param r `f32`
   * @param mass `f32`
   * @returns `i32`
   */
  export function alloc(eid: number, x: number, y: number, z: number, r: number, mass: number): number;
  /**
   * assembly/index/freeEntity
   * @param eid `i32`
   */
  export function freeEntity(eid: number): void;
  /**
   * assembly/index/impulse
   * @param eid `i32`
   * @param ix `f32`
   * @param iy `f32`
   * @param iz `f32`
   * @returns `i32`
   */
  export function impulse(eid: number, ix: number, iy: number, iz: number): number;
  /**
   * assembly/index/step
   * @param dt `f32`
   * @returns `i32`
   */
  export function step(dt: number): number;
}
/** Instantiates the compiled WebAssembly module with the given imports. */
export declare function instantiate(module: WebAssembly.Module, imports: {
  env: unknown,
}): Promise<typeof __AdaptedExports>;
