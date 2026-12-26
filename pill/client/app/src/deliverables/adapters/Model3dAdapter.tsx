// 3D models (`kind: "model3d"`), by three.js (0.187.0), loaded the first time a model opens: glTF/GLB, STL, OBJ and
// PLY. CAD files (STEP, IGES, DXF) never come here: nothing converts them, so `routing.ts` leaves them to the fallback
// card, which says there is no preview, with the file's kind, size and Download. Where WebGL doesn't start there is a
// notice, never a blank canvas. Orbit, pan and zoom; reset the camera; wireframe; the model's bounding box in its own
// units; and a click on the surface pins a `model` selector: the world point, its surface normal and the camera it
// was seen from.
//
// Under the app's own policy (`connect-src` allows neither `data:` nor `blob:`): the model's own bytes are read here
// (whole, of any size, said as they come in, stopped by Cancel or when the model changes or the view leaves; a card's
// glimpse at most `CARD_MOST`) and handed to the loader's `parse`, so no
// loader fetches the file; a glTF's embedded `data:` buffers are decoded in memory rather than fetched; and its
// pictures load through `TextureLoader` (an `<img>`, under `img-src`, which allows `blob:` and `data:`) rather than
// `ImageBitmapLoader` (a `fetch`). Any other address a model names (a texture on another host, a `.bin` beside it) is
// refused. Everything made on the GPU (renderer, geometries, materials, textures) and the size watcher are let go when
// the model changes, when it fails to open, and on cleanup.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type * as ThreeNS from "three";
import type { DeliverableAdapter, DeliverableAdapterProps } from "./types";
import { capabilitiesFor, handles } from "./routing";
import { deliverableExt } from "../office/officeFormats";
import { CARD_MOST, decodeDataUri, model3dState, webglAvailable } from "./safety";
import type { Model3dState } from "./safety";
import { emitIfValid, modelSelector } from "./selectors";
import { DROPPED, FileTile, Notice, Streaming, Tool, ToolGroup, fetchBounded, notesOfKind, useReread, useViewerSaveState } from "./shared";
import { throttled } from "../../files/progress";
import type { StreamProgress } from "../../files/progress";
import { pressOnNumberReach, reachTracker } from "./pinReach";

type Three = typeof ThreeNS;
type Format = "glb" | "gltf" | "stl" | "obj" | "ply";
type Orbit = InstanceType<typeof import("three/examples/jsm/controls/OrbitControls.js").OrbitControls>;

/** A click that moved less than this many pixels is a click, not an orbit. */
const CLICK_MOST_PX = 4;

let threeLib: Promise<{ T: Three; Orbit: typeof import("three/examples/jsm/controls/OrbitControls.js").OrbitControls }> | undefined;
const loadThree = () =>
  (threeLib ??= Promise.all([import("three"), import("three/examples/jsm/controls/OrbitControls.js")])
    .then(([T, o]) => ({ T, Orbit: o.OrbitControls }))
    .catch((e: unknown) => {
      threeLib = undefined;
      throw e;
    }));

/**
 * How far back the camera stands to see a sphere of `radius` whole (`#29424`): by the narrower of its two angles of
 * view. Upright (a phone, a tablet on its end) the across angle is the narrower, and framing by the up-and-down one
 * alone cut the model's sides off. `pad` leaves a little room round it.
 */
export function frameDistance(radius: number, fovDeg: number, aspect: number, pad = 1.12): number {
  const vHalf = (fovDeg * Math.PI) / 360;
  const hHalf = Math.atan(Math.tan(vHalf) * Math.max(aspect, 0.1));
  const half = Math.min(vHalf, hHalf);
  return (radius / Math.sin(Math.max(half, 1e-4))) * pad;
}

/** The model's read broke off (the line dropped): worth Try again. */
class Dropped extends Error {}

/** Bytes as the exact `ArrayBuffer` a loader's `parse` takes. */
const arrayBufferOf = (b: Uint8Array): ArrayBuffer => b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength) as ArrayBuffer;

/**
 * A model parsed from its own bytes by the loader for its format. Nothing is fetched: a glTF's `data:` buffers are
 * decoded here (all of them together no larger than the file they are written in), its pictures load by `<img>` (`TextureLoader`), and any
 * other address it names is refused.
 */
async function parseModel(T: Three, format: Format, bytes: Uint8Array): Promise<ThreeNS.Object3D> {
  const manager = new T.LoadingManager();
  // Only what the file embeds (`data:`/`blob:`) may load: a texture on another host is never fetched.
  manager.setURLModifier((u) => (u.startsWith("data:") || u.startsWith("blob:") ? u : "data:,"));
  const material = () => new T.MeshStandardMaterial({ color: 0xb8bcc4, metalness: 0.1, roughness: 0.75, side: T.DoubleSide });
  switch (format) {
    case "glb":
    case "gltf": {
      const { GLTFLoader } = await import("three/examples/jsm/loaders/GLTFLoader.js");
      const loader = new GLTFLoader(manager);
      let decoded = 0;
      loader.register((parser) => {
        // Pictures through an `<img>` (`img-src`), never `ImageBitmapLoader`'s `fetch` (`connect-src`).
        parser.textureLoader = new T.TextureLoader(manager);
        // Buffers: a `data:` one decoded here, anything else refused (the app's policy would block the fetch anyway).
        const files = parser.fileLoader;
        files.load = ((url: string, onLoad?: (data: ArrayBuffer) => void, _progress?: unknown, onError?: (err: unknown) => void) => {
          try {
            if (!url.startsWith("data:")) throw new Error("A model's other files aren’t opened here");
            const b = decodeDataUri(url, bytes.byteLength - decoded);
            decoded += b.byteLength;
            queueMicrotask(() => onLoad?.(arrayBufferOf(b)));
          } catch (e) {
            queueMicrotask(() => onError?.(e));
          }
        }) as unknown as typeof files.load;
        return { name: "pill_local_only" };
      });
      const scene = await new Promise<ThreeNS.Group>((res, rej) => loader.parse(arrayBufferOf(bytes), "", (gltf) => res(gltf.scene), (e) => rej(e)));
      return scene;
    }
    case "stl": {
      const { STLLoader } = await import("three/examples/jsm/loaders/STLLoader.js");
      const geo = new STLLoader(manager).parse(arrayBufferOf(bytes));
      geo.computeVertexNormals();
      return new T.Mesh(geo, material());
    }
    case "obj": {
      const { OBJLoader } = await import("three/examples/jsm/loaders/OBJLoader.js");
      const group = new OBJLoader(manager).parse(new TextDecoder().decode(bytes));
      group.traverse((o) => {
        if ((o as ThreeNS.Mesh).isMesh) (o as ThreeNS.Mesh).material = material();
      });
      return group;
    }
    case "ply": {
      const { PLYLoader } = await import("three/examples/jsm/loaders/PLYLoader.js");
      const geo = new PLYLoader(manager).parse(arrayBufferOf(bytes));
      // A PLY with faces is a surface; with none, a point cloud.
      if (geo.index) {
        if (!geo.getAttribute("normal")) geo.computeVertexNormals();
        const m = material();
        if (geo.getAttribute("color")) m.vertexColors = true;
        return new T.Mesh(geo, m);
      }
      return new T.Points(geo, new T.PointsMaterial({ size: 0.01, vertexColors: !!geo.getAttribute("color"), sizeAttenuation: true }));
    }
  }
}

/** Every geometry, material and texture under `root`, let go. */
function disposeTree(root: ThreeNS.Object3D): void {
  root.traverse((o) => {
    const m = o as ThreeNS.Mesh;
    m.geometry?.dispose();
    const mats = Array.isArray(m.material) ? m.material : m.material ? [m.material] : [];
    for (const mat of mats) {
      for (const v of Object.values(mat)) if (v && typeof v === "object" && (v as ThreeNS.Texture).isTexture) (v as ThreeNS.Texture).dispose();
      mat.dispose();
    }
  });
}

/** The names from the model's root down to `o`, as `mesh_path` (none when nothing on the way is named). */
function meshPath(root: ThreeNS.Object3D, o: ThreeNS.Object3D): string | null {
  const names: string[] = [];
  for (let at: ThreeNS.Object3D | null = o; at && at !== root; at = at.parent) if (at.name.trim()) names.unshift(at.name);
  return names.length ? names.join("/") : null;
}

const round3 = (v: number) => Number(v.toPrecision(4));

function Model3dView(props: DeliverableAdapterProps): JSX.Element {
  useViewerSaveState(props);
  const webgl = typeof document !== "undefined" && webglAvailable(document as unknown as Parameters<typeof webglAvailable>[0]);
  const state = createMemo<Model3dState>(() => model3dState(deliverableExt(props.deliverable), webgl));
  const [loading, setLoading] = createSignal(false, { ownedWrite: true });
  /** How far the read of its bytes has got; null before the first, and once they are all in. */
  const [progress, setProgress] = createSignal<StreamProgress | null>(null, { ownedWrite: true });
  /** Its bytes not read: cancelled by the reader (`load`), or more than a card's glimpse reads. */
  const [tile, setTile] = createSignal<{ size: number | null; load: boolean } | null>(null, { ownedWrite: true });
  const [failed, setFailed] = createSignal<string | null>(null, { ownedWrite: true });
  /** The model's read broke off: Try again, and by itself on a new line. `turn`: bumped to read it anew. */
  const [dropped, setDropped] = createSignal(false, { ownedWrite: true });
  const [turn, setTurn] = createSignal(0, { ownedWrite: true });
  const reread = useReread(dropped, () => props.fileUrl, () => setTurn((n) => n + 1));
  const [dims, setDims] = createSignal<[number, number, number] | null>(null, { ownedWrite: true });
  const [wire, setWire] = createSignal(false, { ownedWrite: true });
  const notes = createMemo(() => notesOfKind(props.notes, "model"));
  let host: HTMLDivElement | undefined;
  /** Each note's pin, by note id: moved in place after every draw, never made again as the camera turns. */
  const pinEls = new Map<string, HTMLElement>();

  // What is live on the GPU for the model shown now; all of it is let go when the model changes or the view leaves.
  type Live = {
    T: Three;
    renderer: ThreeNS.WebGLRenderer;
    scene: ThreeNS.Scene;
    camera: ThreeNS.PerspectiveCamera;
    controls: Orbit;
    model: ThreeNS.Object3D | null;
    ro: ResizeObserver | null;
    draw: () => void;
    /** The model's bounding sphere, once it has opened: what `frame` fits the camera to. */
    bounds: { center: ThreeNS.Vector3; radius: number } | null;
  };
  let live: Live | null = null;
  let reading: AbortController | null = null;
  let gen = 0;
  /** The press under way, or the last one, went to the canvas from a pin's reach: a tap opened its note on its way up, a
   *  drag turned the model, and either moves every pin. A finger's click after it goes to what stands under the finger by
   *  then, though the canvas holds the pointer: maybe another pin, so it opens none. Until the next press: a second
   *  finger's is the same pinch's, and lets nothing go. */
  let tapped = false;
  /** The pointers sent on to the canvas from a pin's reach and still down. The canvas is asked to hold each, yet WebKit
   *  gives the lift of a finger that never moved to the pin it landed on: that lift is the canvas's all the same. */
  const forwarded = new Set<number>();
  const teardown = () => {
    gen++;
    // The canvas that took a press goes with the model: the rest of that press is the pin's own.
    forwarded.clear();
    tapped = false;
    // A read still in flight is stopped.
    reading?.abort();
    reading = null;
    const l = live;
    live = null;
    if (!l) return;
    l.ro?.disconnect();
    l.controls.dispose();
    if (l.model) {
      l.scene.remove(l.model);
      disposeTree(l.model);
    }
    l.scene.traverse((o) => (o as ThreeNS.Light).dispose?.());
    l.renderer.dispose();
    l.renderer.forceContextLoss();
    l.renderer.domElement.remove();
  };
  onCleanup(teardown);

  /** The note pins' places on screen, after every draw: each pin's own element moved, nothing redrawn. */
  const placePins = () => {
    const l = live;
    if (!l || !host) return;
    const w = host.clientWidth;
    const h = host.clientHeight;
    const v = new l.T.Vector3();
    for (const m of notes()) {
      const el = pinEls.get(m.note.id);
      if (!el) continue;
      v.set(m.sel.world_pos[0], m.sel.world_pos[1], m.sel.world_pos[2]).project(l.camera);
      el.hidden = v.z > 1 || v.z < -1;
      el.style.left = `${((v.x + 1) / 2) * w}px`;
      el.style.top = `${((1 - v.y) / 2) * h}px`;
    }
  };

  /**
   * What the model is loaded for, as words: a format and its address. A record read again (every `REREAD_MS`) is a new
   * `state()` object and a new tuple each time; keyed on those, the model was torn down, fetched and drawn again with its
   * camera reset (`#38144`, `engineering/solid-2-ui-hazards` §1). Anything but a load is "", torn down once.
   */
  const loadKey = createMemo(() => {
    const s = state();
    const u = props.fileUrl;
    return s.s === "load" && u ? `${s.format}|${turn()}|${u}` : "";
  });
  createEffect(
    loadKey,
    () => {
      const s = untrack(state);
      const url = untrack(() => props.fileUrl);
      teardown();
      setFailed(null);
      setDropped(false);
      setDims(null);
      setProgress(null);
      setTile(null);
      if (s.s !== "load" || !host || !url) return;
      const mine = gen;
      const ctl = new AbortController();
      reading = ctl;
      setLoading(true);
      const card = untrack(() => props.placement) === "inline";
      const said = throttled((p) => mine === gen && void setProgress(p));
      Promise.all([loadThree(), fetchBounded(url, card ? CARD_MOST : Infinity, ctl.signal, said).catch((e: unknown) => Promise.reject(e instanceof Error && e.name === "AbortError" ? e : new Dropped()))])
        .then(async ([{ T, Orbit }, got]) => {
          said.stop();
          if (mine !== gen || !host) return;
          setProgress(null);
          if (got.s === "no") throw new Error(got.why);
          if (got.s === "big") {
            setLoading(false);
            return void setTile({ size: got.size, load: false });
          }
          if (got.s !== "ok") return;
          let renderer: ThreeNS.WebGLRenderer;
          try {
            renderer = new T.WebGLRenderer({ antialias: true, alpha: true, powerPreference: "default" });
          } catch {
            throw new Error("3D drawing isn’t available in this browser");
          }
          renderer.setPixelRatio(Math.min(2, globalThis.devicePixelRatio || 1));
          renderer.outputColorSpace = T.SRGBColorSpace;
          renderer.domElement.className = "dla-3d-canvas";
          host.prepend(renderer.domElement);
          const scene = new T.Scene();
          scene.add(new T.HemisphereLight(0xffffff, 0x444450, 1.4));
          const sun = new T.DirectionalLight(0xffffff, 1.6);
          sun.position.set(3, 5, 4);
          scene.add(sun);
          const camera = new T.PerspectiveCamera(45, 1, 0.01, 1000);
          const controls = new Orbit(camera, renderer.domElement);
          const draw = () => {
            renderer.render(scene, camera);
            placePins();
          };
          controls.addEventListener("change", draw);
          const fit = () => {
            if (!host) return;
            const w = Math.max(1, host.clientWidth);
            const h = Math.max(1, host.clientHeight);
            renderer.setSize(w, h, false);
            camera.aspect = w / h;
            camera.updateProjectionMatrix();
            draw();
          };
          const ro = typeof ResizeObserver === "function" ? new ResizeObserver(fit) : null;
          ro?.observe(host);
          live = { T, renderer, scene, camera, controls, model: null, ro, draw, bounds: null };
          fit();
          const root = await parseModel(T, s.format, got.bytes);
          if (mine !== gen || !live) {
            disposeTree(root);
            return;
          }
          live.model = root;
          scene.add(root);
          // Framed: the camera back far enough to see the whole box, looking at its center.
          const box = new T.Box3().setFromObject(root);
          const size = box.getSize(new T.Vector3());
          const center = box.getCenter(new T.Vector3());
          setDims([round3(size.x), round3(size.y), round3(size.z)]);
          live.bounds = { center, radius: Math.max(size.length() / 2, 1e-6) };
          // At the host's size as it is now, then framed for it.
          fit();
          frame();
          applyWire(wire());
          showChosen(props.selectedNoteId);
          draw();
          setLoading(false);
        })
        .catch((e: unknown) => {
          said.stop();
          if (mine !== gen) return;
          // A model that didn't open lets go of its renderer and WebGL context at once, not at unmount.
          teardown();
          setLoading(false);
          if (e instanceof Dropped) {
            setDropped(true);
            return void setFailed(DROPPED.title);
          }
          setFailed(e instanceof Error && e.name !== "AbortError" && /available|aren’t opened/.test(e.message) ? e.message : "This model couldn’t be opened");
        });
    },
  );

  /** Cancel: the read let go; Load model starts it over. */
  const cancel = () => {
    const size = untrack(progress)?.total ?? null;
    teardown();
    setLoading(false);
    setProgress(null);
    setTile({ size, load: true });
  };

  /**
   * Framed: the camera back far enough to see the whole model in the view's shape as it is now, looking at its center.
   * Run once the model opens and again by Reset view, so a view resized since (a phone turned, Expanded to beside the
   * thread) is framed for its own shape, never the one it opened in (`#29425`).
   */
  const frame = () => {
    const l = live;
    const b = l?.bounds;
    if (!l || !b) return;
    const { camera, controls } = l;
    const dist = frameDistance(b.radius, camera.fov, camera.aspect);
    camera.near = Math.max(dist / 1000, 1e-4);
    camera.far = dist * 100;
    camera.position.copy(b.center).add(new l.T.Vector3(1, 0.7, 1).normalize().multiplyScalar(dist));
    camera.updateProjectionMatrix();
    controls.target.copy(b.center);
    controls.update();
    controls.saveState();
    l.draw();
  };

  const applyWire = (on: boolean) => {
    live?.model?.traverse((o) => {
      const m = o as ThreeNS.Mesh;
      const mats = Array.isArray(m.material) ? m.material : m.material ? [m.material] : [];
      for (const mat of mats) if ("wireframe" in mat) (mat as ThreeNS.MeshStandardMaterial).wireframe = on;
    });
    live?.draw();
  };
  createEffect(wire, (on) => applyWire(on));
  // Pins added or taken off are placed once their elements are there.
  createEffect(notes, () => queueMicrotask(placePins));

  /** The camera back to where a note was seen from (or looking at its point). */
  const showChosen = (id: string | null) => {
    const l = live;
    const m = id ? notes().find((x) => x.note.id === id) : undefined;
    if (!l || !m) return;
    const [x, y, z] = m.sel.world_pos;
    if (m.sel.camera) {
      const c = m.sel.camera;
      l.camera.position.set(c[0], c[1], c[2]);
      l.controls.target.set(c[3], c[4], c[5]);
    } else l.controls.target.set(x, y, z);
    l.controls.update();
    l.draw();
  };
  // A note chosen before the model opened is shown once it has (`showChosen` after load).
  createEffect(
    () => props.selectedNoteId,
    (id) => showChosen(id),
  );

  let downAt: { x: number; y: number } | null = null;
  /** A press on a pin's finger reach (pinReach.ts): the model's, sent on to its canvas, so a drag from there turns it as
   *  from anywhere on it; a tap there opens the note, never marks the model behind it. */
  const reach = reachTracker();
  const onDown = (e: PointerEvent) => {
    if (e.isPrimary) tapped = false;
    // Only the main button's first pointer taps: a second finger makes it a pinch, which neither opens nor marks.
    const main = e.button === 0 && e.isPrimary;
    const via = reach.take();
    reach.begin(main ? via : null, e);
    downAt = main ? { x: e.clientX, y: e.clientY } : null;
  };
  /** A press the browser took over: nothing opens, nothing is marked. */
  const onCancel = (e: PointerEvent) => {
    forwarded.delete(e.pointerId);
    reach.cancel();
    downAt = null;
  };
  const onUp = (e: PointerEvent) => {
    forwarded.delete(e.pointerId);
    // A second finger's lift ends no tap: its press already made this a pinch.
    if (!e.isPrimary) return;
    const l = live;
    const from = downAt;
    downAt = null;
    const tap = reach.end(e);
    if (tap) {
      tapped = true;
      return void props.onNoteSelect(tap);
    }
    if (!l || !l.model || !from || props.readOnly || !host) return;
    if (Math.hypot(e.clientX - from.x, e.clientY - from.y) > CLICK_MOST_PX) return;
    const r = l.renderer.domElement.getBoundingClientRect();
    const ndc = new l.T.Vector2(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
    const ray = new l.T.Raycaster();
    ray.setFromCamera(ndc, l.camera);
    const hit = ray.intersectObject(l.model, true)[0];
    if (!hit) return;
    const n = hit.face ? hit.face.normal.clone().transformDirection(hit.object.matrixWorld) : null;
    const c = l.camera.position;
    const t = l.controls.target;
    emitIfValid(
      modelSelector([hit.point.x, hit.point.y, hit.point.z], n ? [n.x, n.y, n.z] : null, [c.x, c.y, c.z, t.x, t.y, t.z], meshPath(l.model, hit.object)),
      props.onSelectAnchor,
    );
  };

  const reset = () => {
    const l = live;
    if (!l) return;
    if (l.bounds) return frame();
    l.controls.reset();
    l.draw();
  };

  return (
    <div class="dla dla-3d" data-placement={props.placement}>
      <Show
        when={state().s === "load" && !failed() && !tile()}
        fallback={
          <Show
            when={!tile()}
            fallback={<FileTile kind={deliverableExt(props.deliverable).toUpperCase() || "3D model"} size={tile()?.size ?? props.revision?.byte_size ?? null} inline={props.placement === "inline"} action={tile()?.load ? { label: "Load model", run: reread } : undefined} />}
          >
          <Notice
            title={failed() ?? (state().s === "nowebgl" ? "3D drawing isn’t available here" : "This model format can’t be shown here")}
            detail={
              dropped()
                ? DROPPED.detail
                : state().s === "nowebgl"
                  ? "This browser or device has WebGL turned off. Download the file to open it elsewhere."
                  : undefined
            }
            {...(dropped() && props.placement !== "inline" ? { action: { label: "Try again", run: reread } } : {})}
          />
          </Show>
        }
      >
        {/* They do nothing until there is a model to use them on. */}
        <div class="dla-tools" role="toolbar" aria-label="Model tools">
          <ToolGroup label="View">
            <Tool icon="i-reset" label="Reset view" disabled={!dims()} onClick={reset} />
            <Tool icon="i-mesh" label="Wireframe" pressed={wire()} disabled={!dims()} onClick={() => setWire((w) => !w)} />
          </ToolGroup>
          <Show when={dims()}>{(d) => <span class="dla-readout dla-tools-end"><bdi dir="ltr">{`${d()[0]} × ${d()[1]} × ${d()[2]}`}</bdi></span>}</Show>
        </div>
        {/* A drag here turns the model: never the phone's swipe back from the screen's edge (shell/swipeBack.ts). */}
        <div class="dla-3d-host" data-no-swipe-back={props.placement === "inline" ? undefined : ""} ref={(el) => (host = el)} onPointerDown={onDown} onPointerUp={onUp} onPointerCancel={onCancel} role="group" aria-label={props.deliverable.name}>
          <Show when={loading()}>
            <Streaming name={props.deliverable.name} progress={progress()} onCancel={cancel} opening="Opening the model" inline={props.placement === "inline"} />
          </Show>
          <For each={notes()}>
            {(m) => {
              let btn: HTMLButtonElement | undefined;
              onCleanup(() => {
                if (btn && pinEls.get(m.note.id) === btn) pinEls.delete(m.note.id);
              });
              return (
                <button
                  type="button"
                  class="dla-pin dla-3d-pin"
                  hidden
                  ref={(el) => {
                    btn = el;
                    pinEls.set(m.note.id, el);
                  }}
                  data-selected={props.selectedNoteId === m.note.id ? "" : undefined}
                  data-resolved={m.note.status === "resolved" ? "" : undefined}
                  aria-label={`Note ${m.n}`}
                  onPointerDown={(e) => {
                    // A press on the painted number is the pin's. On its finger reach, the canvas's: the same press
                    // sent on to it, which the host hears as any other.
                    if (e.isPrimary) tapped = false;
                    // A new press: an earlier one of this pointer is over, even if its lift was lost.
                    forwarded.delete(e.pointerId);
                    if (!reach.pin(e, m.note.id, pressOnNumberReach)) return;
                    e.stopPropagation();
                    const canvas = live?.renderer.domElement;
                    // No model there to turn (it is read again): the press ends here, never kept for the next one.
                    if (!canvas) return void reach.take();
                    canvas.dispatchEvent(new PointerEvent(e.type, e));
                    forwarded.add(e.pointerId);
                    // Only now: the host's own press handler, run within the line above, lets the last one's go.
                    tapped = true;
                    // The controls hold the first pointer alone; a second finger's lift must reach them too, never end
                    // at this pin, or they would count it down for good.
                    try {
                      canvas.setPointerCapture(e.pointerId);
                    } catch {
                      // A pointer no longer down: nothing to hold.
                    }
                  }}
                  // The lift of a press sent on goes on too: to the host, whose tap it may be, and to the document, where
                  // the controls hear it.
                  onPointerUp={(e) => {
                    if (!forwarded.delete(e.pointerId)) e.stopPropagation();
                  }}
                  // The controls hear a cancel on the canvas alone, so it is sent there, and the host hears it from there.
                  onPointerCancel={(e) => {
                    if (!forwarded.delete(e.pointerId)) return;
                    e.stopPropagation();
                    live?.renderer.domElement.dispatchEvent(new PointerEvent(e.type, e));
                  }}
                  // A key's click (`detail` 0) is always the pin's own.
                  onClick={(e) => (!tapped || e.detail === 0) && reach.click(e) && props.onNoteSelect(m.note.id)}
                >
                  <span class="dla-pin-n">{m.n}</span>
                </button>
              );
            }}
          </For>
        </div>
      </Show>
    </div>
  );
}

export const model3dAdapter: DeliverableAdapter = {
  id: "builtin.model3d",
  kind: "model3d",
  canHandle: handles("model3d"),
  capabilities: (mime, ext) => capabilitiesFor("model3d", mime, ext),
  Component: Model3dView,
};
