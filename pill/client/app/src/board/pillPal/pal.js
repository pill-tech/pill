// Procedural Pill Pal (final canon 2026-11-28): Ink Vinyl cel body with crisp ink contours, tall lathe
// capsule (~1.86 shell height/width), recessed seam gasket, obsidian bead eyes, modular parts and the
// Crown Halo harness glyph (official multi-colour mark floating above the head with a soft halo).
// Headwear is built in a "dome frame" centred on the head sphere: rotating about the sphere centre keeps
// every rim flush on the dome at any tilt, on every silhouette.
import * as THREE from './vendor/three.module.js';
import { colourHex } from './traits';
import { iconCanvas, haloHex, normalizeHarness } from './icons';

const TAU = Math.PI * 2;
const Z = new THREE.Vector3(0, 0, 1);
// r: shell radius, h: shell height. classic h / (2r) = 1.864 to match the tall capsule reference.
export const SHAPES = {
  classic: { r: 0.33, h: 1.23, lean: 0 },
  chubby: { r: 0.365, h: 1.17, lean: 0 },
  sleek: { r: 0.295, h: 1.27, lean: 0 },
  jaunty: { r: 0.33, h: 1.23, lean: 0.13 },
};
const SEAM_AT = 0.49; // waist split as a fraction of shell height
const CREAM = '#F4ECDF';
const IVORY = '#F0DDCB'; // canonical warm ivory upper shell
const INK = '#141311';
const SOFT_INK = '#2A2B27';
const OUTLINE = '#1A1B18';
const WHITE = new THREE.Color('#ffffff');
const Y0 = 0.05; // body bottom pole above the ground
const SEG = 112;
const BEVEL = 0.022;
const GAP = 0.0045;
const LINE = 0.0088; // body contour
const LINE_PART = 0.0058; // headwear / accessory contour

// ---------- shared textures ----------
let radialTex, shadowTex, contactTex, sparkTex, haloTex;
export function sharedTextures() {
  if (radialTex) return { radialTex, shadowTex, contactTex, sparkTex, haloTex };
  const mk = (px, draw) => { const c = document.createElement('canvas'); c.width = c.height = px; draw(c.getContext('2d'), px); const t = new THREE.CanvasTexture(c); t.colorSpace = THREE.SRGBColorSpace; return t; };
  const radial = (stops) => (g, p) => { const r = g.createRadialGradient(p / 2, p / 2, 0, p / 2, p / 2, p / 2); for (const [o, c] of stops) r.addColorStop(o, c); g.fillStyle = r; g.fillRect(0, 0, p, p); };
  radialTex = mk(128, radial([[0, 'rgba(255,255,255,1)'], [0.22, 'rgba(255,255,255,.6)'], [0.55, 'rgba(255,255,255,.16)'], [1, 'rgba(255,255,255,0)']]));
  // the core is no brighter than the inner ring, so the glow never fills the gaps between thin rays
  haloTex = mk(256, radial([[0, 'rgba(255,255,255,.5)'], [0.3, 'rgba(255,255,255,.56)'], [0.62, 'rgba(255,255,255,.17)'], [1, 'rgba(255,255,255,0)']]));
  shadowTex = mk(256, radial([[0, 'rgba(0,0,0,.75)'], [0.35, 'rgba(0,0,0,.42)'], [0.7, 'rgba(0,0,0,.1)'], [1, 'rgba(0,0,0,0)']]));
  contactTex = mk(128, radial([[0, 'rgba(0,0,0,1)'], [0.4, 'rgba(0,0,0,.8)'], [0.75, 'rgba(0,0,0,.18)'], [1, 'rgba(0,0,0,0)']]));
  sparkTex = mk(64, (g, p) => { g.fillStyle = '#fff'; g.translate(p / 2, p / 2); const R = p * 0.48, k = p * 0.06; g.beginPath(); g.moveTo(0, -R); g.quadraticCurveTo(k, -k, R, 0); g.quadraticCurveTo(k, k, 0, R); g.quadraticCurveTo(-k, k, -R, 0); g.quadraticCurveTo(-k, -k, 0, -R); g.fill(); });
  return { radialTex, shadowTex, contactTex, sparkTex, haloTex };
}

// Official harness marks as sprite textures, shared by every Pal (never disposed per Pal).
const iconTexCache = new Map();
export function iconTexture(harness, theme) {
  const key = `${harness}:${theme}`;
  if (iconTexCache.has(key)) return iconTexCache.get(key);
  const t = new THREE.CanvasTexture(iconCanvas(harness, theme, 512, 0.9));
  t.colorSpace = THREE.SRGBColorSpace; t.anisotropy = 8;
  t.minFilter = THREE.LinearMipmapLinearFilter; t.magFilter = THREE.LinearFilter; t.generateMipmaps = true;
  iconTexCache.set(key, t);
  return t;
}

// ---------- colour helpers ----------
const tmpC = new THREE.Color();
function hsl(hex) { tmpC.set(hex); const o = {}; tmpC.getHSL(o, THREE.SRGBColorSpace); return o; }
function fromHsl(h, s, l) { return '#' + new THREE.Color().setHSL(((h % 1) + 1) % 1, s, l, THREE.SRGBColorSpace).getHexString(THREE.SRGBColorSpace); }
function lum(hex) { tmpC.set(hex); return 0.2126 * tmpC.r + 0.7152 * tmpC.g + 0.0722 * tmpC.b; }
function mix(a, b, t) { return '#' + new THREE.Color(a).lerp(new THREE.Color(b), t).getHexString(); }
function hueDist(a, b) { const d = Math.abs(hsl(a).h - hsl(b).h); return Math.min(d, 1 - d); }
function contrasty(a, b) { return Math.abs(lum(a) - lum(b)) > 0.1 || (hueDist(a, b) > 0.1 && hsl(a).s > 0.25 && hsl(b).s > 0.25); }
// Headwear colour guard: walk lightness until the part separates from the head shell AND the stage.
const STAGE_PILL = { dark: '#171815', light: '#EAEAE4' };
let STAGE_HEX = STAGE_PILL;
// The board-post ring: the app's words colour (--text), never the signal orange the logo keeps.
const RING_PILL = { dark: '#F4F4F1', light: '#121311' };
let RING_INK = RING_PILL;
/** The stage and the ring of the palette the page is drawn with (Stage.tsx, from appearance/active.ts); null: Pill Default's. */
export function paintStage(tones) {
  STAGE_HEX = tones ? tones.stage : STAGE_PILL;
  RING_INK = tones ? tones.ring : RING_PILL;
}
function separates(a, b, dl) { return Math.abs(lum(a) - lum(b)) > dl || (hueDist(a, b) > 0.12 && hsl(a).s > 0.3 && hsl(b).s > 0.3 && Math.abs(lum(a) - lum(b)) > dl * 0.35); }
function hatSafe(hex, shell, theme) {
  const stage = STAGE_HEX[theme === 'light' ? 'light' : 'dark'];
  const ok = (c) => separates(c, shell, 0.14) && separates(c, stage, 0.07);
  if (ok(hex)) return hex;
  const o = hsl(hex);
  // light parts darken first (they clash with the ivory shell), dark parts lighten first (dark stage)
  const dirs = lum(hex) > 0.3 ? [-1, 1] : [1, -1];
  for (const d of dirs) for (let i = 1; i <= 16; i++) {
    const l = o.l + d * i * 0.035;
    if (l < 0.06 || l > 0.94) break;
    const c = fromHsl(o.h, Math.max(o.s, 0.28), l);
    if (ok(c)) return c;
  }
  return hex;
}
function distinct(candidate, body, fallback) { return hueDist(candidate, body) < 0.07 && Math.abs(lum(candidate) - lum(body)) < 0.12 ? fallback : candidate; }

// Accent palette: the accent mode picks the colour every headwear / eyewear / accessory part uses,
// so two bots of the same body colour no longer share one locked accent.
function accentHex(mode, body) {
  const b = hsl(body), dark = lum(body) < 0.18;
  const tone = (h) => fromHsl(h, 0.52, dark ? 0.7 : 0.6);
  const comp = tone(b.h + (b.h > 0.1 && b.h < 0.2 ? 0.45 : 0.5));
  const fixed = { cream: '#F6ECD9', ink: '#3D3E39', gold: '#E8AE2E', coral: '#F2766A', mint: '#79D6B4' };
  if (mode === 'split-warm') return tone(b.h + 0.42);
  if (mode === 'split-cool') return tone(b.h + 0.58);
  if (fixed[mode]) return mode === 'cream' || mode === 'ink' ? fixed[mode] : distinct(fixed[mode], body, comp);
  return comp;
}
function partPalette(body, accent = 'comp') {
  const b = hsl(body);
  const dark = lum(body) < 0.18;
  const h2 = b.h + (b.h > 0.1 && b.h < 0.2 ? 0.45 : 0.5);
  const comp = fromHsl(h2, 0.5, dark ? 0.72 : 0.64);
  const deep = fromHsl(h2, 0.42, dark ? 0.55 : 0.36);
  const acc = distinct(accentHex(accent, body), body, comp);
  const accDeep = accent === 'ink' ? INK : mix(acc, '#1a1410', 0.34);
  const accSoft = accent === 'ink' ? '#5A5B55' : mix(acc, '#ffffff', 0.3);
  // pattern ink on the lower shell: the accent when it reads, else a body-derived contrast
  const pattern = contrasty(acc, body) ? acc : (lum(body) > 0.45 ? deep : CREAM);
  return { body, comp, deep, acc, accDeep, accSoft, pattern, cream: CREAM, ink: SOFT_INK, light: lum(body) > 0.45 };
}

// ---------- surface shaders (verified against three r187 chunks) ----------
// Shared surface fx: seam AO, object-space matte grain faded by fwidth, velvet fresnel rim, bounce light.
const FX_VERT_PARS = 'varying vec3 vObjPos;\n';
const FX_FRAG_PARS = `
varying vec3 vObjPos;
uniform float uSeamY;
uniform float uSeamW;
uniform float uSeamK;
uniform float uGrainScale;
uniform float uGrainK;
uniform vec3 uRimColor;
uniform float uRimK;
uniform vec3 uBounceColor;
uniform float uBounceK;
uniform float uBounceH;
uniform vec3 uShadowTint;
uniform float uRampW;
float pp_hash( vec3 p ) { p = fract( p * 0.1031 ); p += dot( p, p.zyx + 31.32 ); return fract( ( p.x + p.y ) * p.z ); }
float pp_noise( vec3 p ) {
	vec3 i = floor( p ); vec3 f = fract( p ); f = f * f * ( 3.0 - 2.0 * f );
	float a = mix( pp_hash( i ), pp_hash( i + vec3( 1.0, 0.0, 0.0 ) ), f.x );
	float b = mix( pp_hash( i + vec3( 0.0, 1.0, 0.0 ) ), pp_hash( i + vec3( 1.0, 1.0, 0.0 ) ), f.x );
	float c = mix( pp_hash( i + vec3( 0.0, 0.0, 1.0 ) ), pp_hash( i + vec3( 1.0, 0.0, 1.0 ) ), f.x );
	float d = mix( pp_hash( i + vec3( 0.0, 1.0, 1.0 ) ), pp_hash( i + vec3( 1.0, 1.0, 1.0 ) ), f.x );
	return mix( mix( a, b, f.y ), mix( c, d, f.y ), f.z );
}
`;
const FX_FRAG_BODY = `
	{
		vec3 ppN = normalize( normal );
		vec3 ppV = normalize( vViewPosition );
		float ppNdV = saturate( dot( ppN, ppV ) );
		float ppAbove = vObjPos.y - uSeamY;
		float ppAO = 1.0 - uSeamK * exp( - abs( ppAbove ) / uSeamW );
		outgoingLight *= ppAO;
		float ppFw = length( fwidth( vObjPos * uGrainScale ) );
		float ppGk = uGrainK * ( 1.0 - smoothstep( 0.5, 1.6, ppFw ) );
		float ppG = pp_noise( vObjPos * uGrainScale ) * 0.65 + pp_noise( vObjPos * uGrainScale * 2.63 + 7.1 ) * 0.35;
		outgoingLight *= 1.0 + ( ppG - 0.5 ) * ppGk;
		outgoingLight += uRimColor * pow( 1.0 - ppNdV, 5.0 ) * uRimK * ppAO * smoothstep( -0.2, 0.7, dot( normalize( ppN.xy + vec2( 1e-4 ) ), vec2( -0.86, 0.5 ) ) );
		float ppB = uBounceK * ( 1.0 - smoothstep( 0.0, uBounceH, ppAbove ) ) * step( 0.0, ppAbove );
		outgoingLight += uBounceColor * ppB * ( 0.4 + 0.6 * ppNdV );
	}
`;
// Cel ramp: soft 3-tone smoothstep bands with a warm shade tint per light (ink uses tight bands).
const CLAY_TOON_PARS = `varying vec3 vViewPosition;
struct ToonMaterial {
	vec3 diffuseColor;
};
// A hard cel band on a capsule traces a peaked "house" / V edge (a straight line down the cylinder
// meeting a curve over the dome). So the upper highlight step is always a soft blend, and a light that
// sits to the side of or behind the subject as seen from the camera (view-space z below ~0.5: the
// rim, or the key on a side / rear orbit) gets a soft terminator too. A key light facing the camera
// keeps the crisp Ink Vinyl edge. The blend
// is continuous in camera angle, so a 360 drag never pops.
float pp_ramp( float t, float w ) {
	float w2 = max( w * 3.0, 0.2 );
	return 0.08 + 0.48 * smoothstep( 0.47 - w, 0.47 + w, t ) + 0.44 * smoothstep( 0.72 - w2, 0.72 + w2, t );
}
void RE_Direct_Toon( const in IncidentLight directLight, const in vec3 geometryPosition, const in vec3 geometryNormal, const in vec3 geometryViewDir, const in vec3 geometryClearcoatNormal, const in ToonMaterial material, inout ReflectedLight reflectedLight ) {
	float t = dot( geometryNormal, directLight.direction ) * 0.5 + 0.5;
	float w = mix( uRampW, 0.24, smoothstep( 0.55, -0.3, directLight.direction.z ) );
	vec3 tone = mix( uShadowTint, vec3( 1.0 ), smoothstep( 0.30, 0.62, t ) );
	reflectedLight.directDiffuse += pp_ramp( t, w ) * tone * directLight.color * BRDF_Lambert( material.diffuseColor );
}
void RE_IndirectDiffuse_Toon( const in vec3 irradiance, const in vec3 geometryPosition, const in vec3 geometryNormal, const in vec3 geometryViewDir, const in vec3 geometryClearcoatNormal, const in ToonMaterial material, inout ReflectedLight reflectedLight ) {
	reflectedLight.indirectDiffuse += irradiance * BRDF_Lambert( material.diffuseColor );
}
#define RE_Direct RE_Direct_Toon
#define RE_IndirectDiffuse RE_IndirectDiffuse_Toon
`;
const CLAY_GRAIN_BUMP = `
	if ( uGrainK > 0.001 ) {
		float gbFw = length( fwidth( vObjPos * uGrainScale ) );
		float gbN = pp_noise( vObjPos * uGrainScale );
		vec2 gbD = vec2( dFdx( gbN ), dFdy( gbN ) ) / max( gbFw, 1e-3 );
		float gbK = uGrainK * 0.035 * ( 1.0 - smoothstep( 0.5, 1.6, gbFw ) );
		normal = normalize( normal - vec3( gbD, 0.0 ) * gbK );
	}
`;

function fxUniforms(o = {}) {
  return {
    uSeamY: { value: o.seamY ?? -10 }, uSeamW: { value: o.seamW ?? 0.028 }, uSeamK: { value: o.seamK ?? 0.42 },
    uGrainScale: { value: o.grainScale ?? 150 }, uGrainK: { value: o.grainK ?? 0.04 },
    uRimColor: { value: new THREE.Color(o.rimColor ?? '#FFF1E2') }, uRimK: { value: o.rimK ?? 0.2 },
    uBounceColor: { value: new THREE.Color('#000000') }, uBounceK: { value: 0 }, uBounceH: { value: o.bounceH ?? 0.2 },
    uShadowTint: { value: new THREE.Color(o.shadowTint ?? '#E7B99A') }, uRampW: { value: o.rampW ?? 0.15 },
  };
}

function withFx(mat, o = {}, kind = 'fx') {
  const U = fxUniforms(o);
  mat.userData.fx = U;
  mat.onBeforeCompile = (shader) => {
    Object.assign(shader.uniforms, U);
    let vs = shader.vertexShader.replace('#include <common>', '#include <common>\n' + FX_VERT_PARS);
    vs = vs.replace('#include <begin_vertex>', '#include <begin_vertex>\n\tvObjPos = transformed;');
    let fs = shader.fragmentShader.replace('#include <common>', '#include <common>\n' + FX_FRAG_PARS);
    if (kind === 'clay') {
      fs = fs.replace('#include <lights_toon_pars_fragment>', CLAY_TOON_PARS);
      fs = fs.replace('#include <normal_fragment_maps>', '#include <normal_fragment_maps>\n' + CLAY_GRAIN_BUMP);
    }
    fs = fs.replace('#include <opaque_fragment>', FX_FRAG_BODY + '\t#include <opaque_fragment>');
    shader.vertexShader = vs; shader.fragmentShader = fs;
  };
  mat.customProgramCacheKey = () => 'pillpal-' + kind + '-v5';
  return mat;
}

// ---------- materials (look-aware; ink is canonical, gloss | vinyl | clay kept for comparison) ----------
let _activeLook = 'ink';
const isToon = () => _activeLook === 'clay' || _activeLook === 'ink';
const PBR_ONLY = ['roughness', 'metalness', 'clearcoat', 'clearcoatRoughness', 'sheen', 'sheenRoughness', 'sheenColor', 'envMapIntensity', 'specularIntensity'];
function toonOpts(o) { const r = { ...o }; for (const k of PBR_ONLY) delete r[k]; delete r.fx; return r; }
function clayM(hex, o = {}) {
  const ink = _activeLook === 'ink';
  return withFx(new THREE.MeshToonMaterial({ color: hex, ...toonOpts(o) }), {
    rampW: ink ? 0.06 : 0.09, grainK: ink ? 0.025 : 0.085, grainScale: 230, rimK: ink ? 0.08 : 1.9, rimColor: mix(hex, '#FFF3E6', 0.62),
    shadowTint: ink ? '#CFA082' : '#D8A888', ...o.fx,
  }, 'clay');
}
function porcelain(hex, o = {}) {
  if (isToon()) return clayM(hex, o);
  const { fx, ...rest } = o;
  if (_activeLook === 'vinyl') {
    return withFx(new THREE.MeshPhysicalMaterial({ color: hex, roughness: 0.66, clearcoat: 0.05, clearcoatRoughness: 0.72, sheen: 0.34, sheenRoughness: 0.76, sheenColor: new THREE.Color('#fffaf2'), ...rest, roughness: Math.max(0.58, rest.roughness || 0.66), clearcoat: 0.05 }), { grainK: 0.025, rimK: 0.08, ...fx });
  }
  return withFx(new THREE.MeshPhysicalMaterial({ color: hex, roughness: 0.2, clearcoat: 1, clearcoatRoughness: 0.07, ...rest }), { grainK: 0, rimK: 0.03, seamK: 0.3, ...fx });
}
function vinyl(hex, o = {}) {
  if (isToon()) return clayM(hex, o);
  const { fx, ...rest } = o;
  if (_activeLook === 'vinyl') return withFx(new THREE.MeshPhysicalMaterial({ color: hex, roughness: 0.72, clearcoat: 0.04, clearcoatRoughness: 0.75, sheen: 0.3, sheenRoughness: 0.8, sheenColor: new THREE.Color('#ffffff'), ...rest, roughness: 0.72, clearcoat: 0.04 }), { grainK: 0.025, rimK: 0.08, ...fx });
  return withFx(new THREE.MeshPhysicalMaterial({ color: hex, roughness: 0.34, clearcoat: 0.85, clearcoatRoughness: 0.14, ...rest }), { grainK: 0, rimK: 0.03, ...fx });
}
function satinM(hex, o = {}) {
  if (isToon()) return clayM(hex, o);
  const { fx, ...rest } = o;
  return withFx(new THREE.MeshPhysicalMaterial({ color: hex, roughness: 0.74, clearcoat: 0.04, clearcoatRoughness: 0.7, sheen: 0.42, sheenRoughness: 0.68, sheenColor: new THREE.Color('#ffffff'), ...rest }), { grainK: 0.02, rimK: 0.06, ...fx });
}
function fabric(hex, o = {}) {
  if (isToon()) return clayM(hex, { ...o, fx: { grainK: 0.08, grainScale: 260, ...o.fx } });
  const { fx, ...rest } = o;
  return withFx(new THREE.MeshPhysicalMaterial({ color: hex, roughness: 0.92, sheen: 1, sheenRoughness: 0.55, sheenColor: new THREE.Color(mix(hex, '#ffffff', 0.55)), ...rest }), { grainK: 0.06, grainScale: 260, rimK: 0.05, ...fx });
}
function metal(hex, rough = 0.25, o = {}) {
  if (isToon()) return new THREE.MeshPhysicalMaterial({ color: hex, metalness: 0.65, roughness: Math.max(0.42, rough + 0.18), clearcoat: 0.08, ...o });
  if (_activeLook === 'vinyl') return new THREE.MeshPhysicalMaterial({ color: hex, metalness: 0.85, roughness: Math.max(0.36, rough + 0.14), clearcoat: 0.1, ...o });
  return new THREE.MeshPhysicalMaterial({ color: hex, metalness: 1, roughness: rough, clearcoat: 0.3, clearcoatRoughness: 0.2, ...o });
}
// Gold for the crown: a cel gold in the toon looks (metal reads muddy at the low ink env), real metal in gloss.
function goldM() {
  if (isToon()) return clayM('#EDB63A', { fx: { shadowTint: '#C98A3A', rimK: 0.25, rimColor: '#FFF1C4' } });
  return metal('#E9B43A', 0.22);
}
function inkM() {
  if (_activeLook === 'gloss') return new THREE.MeshPhysicalMaterial({ color: INK, roughness: 0.1, clearcoat: 1, clearcoatRoughness: 0.03 });
  return new THREE.MeshStandardMaterial({ color: '#1A1714', roughness: 0.55, metalness: 0 });
}
function eyeM() {
  return new THREE.MeshPhysicalMaterial({ color: '#0C0B0A', roughness: 0.14, metalness: 0, clearcoat: 1, clearcoatRoughness: 0.04, specularIntensity: 0.9 });
}
// Enamel takes a deep, saturated tone of the body colour (or of the accent on near-neutral bodies),
// so it never reads as the graphite gasket.
function enamelHex(P) {
  const b = hsl(P.body), src = b.s < 0.18 ? hsl(P.acc) : b;
  return fromHsl(src.h, Math.min(0.78, Math.max(0.5, src.s + 0.12)), THREE.MathUtils.clamp(src.l * 0.5, 0.2, 0.34));
}
function seamMat(id, P) {
  if (id === 'brass') return metal('#C9A458', 0.32);
  if (id === 'chrome') return metal('#E2E4E8', 0.07);
  if (id === 'enamel') return porcelain(enamelHex(P), { roughness: 0.45, fx: { grainK: 0.015, rimK: 0.04 } });
  return new THREE.MeshPhysicalMaterial({ color: '#2B2C29', roughness: 0.38, metalness: 0.25, clearcoat: 0.6, clearcoatRoughness: 0.2 });
}

// Inflate along normals in the mesh's *scaled* space, so a squashed sphere (leaf, ear, arm) gets an
// even contour: local offset = t * S^-1 * normalize(S^-1 n).
function inflateScaled(geo, sx, sy, sz, t) {
  const g = geo.clone();
  if (!g.attributes.normal) g.computeVertexNormals();
  const p = g.attributes.position, n = g.attributes.normal, v = new THREE.Vector3();
  for (let i = 0; i < p.count; i++) {
    v.set(n.getX(i) / sx, n.getY(i) / sy, n.getZ(i) / sz).normalize();
    p.setXYZ(i, p.getX(i) + (v.x * t) / sx, p.getY(i) + (v.y * t) / sy, p.getZ(i) + (v.z * t) / sz);
  }
  p.needsUpdate = true;
  return g;
}

// ---------- geometry helpers ----------
function tube(points, radius, seg = 48, closed = false) {
  const curve = new THREE.CatmullRomCurve3(points, closed, 'centripetal');
  return new THREE.TubeGeometry(curve, seg, radius, 10, closed);
}
function capTubeEnds(group, points, radius, mat) {
  for (const p of [points[0], points[points.length - 1]]) { const m = new THREE.Mesh(new THREE.SphereGeometry(radius, 12, 8), mat); m.position.copy(p); group.add(m); }
}
function roundBox(w, h, d, r) {
  const s = new THREE.Shape();
  s.moveTo(-w / 2 + r, -h / 2); s.lineTo(w / 2 - r, -h / 2); s.quadraticCurveTo(w / 2, -h / 2, w / 2, -h / 2 + r);
  s.lineTo(w / 2, h / 2 - r); s.quadraticCurveTo(w / 2, h / 2, w / 2 - r, h / 2); s.lineTo(-w / 2 + r, h / 2);
  s.quadraticCurveTo(-w / 2, h / 2, -w / 2, h / 2 - r); s.lineTo(-w / 2, -h / 2 + r); s.quadraticCurveTo(-w / 2, -h / 2, -w / 2 + r, -h / 2);
  const bev = Math.min(r * 0.6, d * 0.45);
  const g = new THREE.ExtrudeGeometry(s, { depth: d - bev * 2, bevelEnabled: true, bevelThickness: bev, bevelSize: bev, bevelSegments: 4, curveSegments: 10 });
  g.translate(0, 0, -(d - bev * 2) / 2);
  return g;
}
function bendCyl(geo, R) { // wrap a flat front-facing part around a vertical cylinder of radius R
  const p = geo.attributes.position;
  for (let i = 0; i < p.count; i++) { const x = p.getX(i); p.setZ(i, p.getZ(i) - (x * x) / (2 * R)); }
  geo.computeVertexNormals();
  return geo;
}

// ---------- the Pal ----------
export class Pal {
  constructor(config, opts = {}) {
    this.config = { ...config };
    this.opts = opts; // { look, harness, theme, state, ink }
    this.disposables = [];
    this.holder = new THREE.Group(); // stays on the ground
    this.root = new THREE.Group(); // hop translation
    this.pivot = new THREE.Group(); // rotations about the feet
    this.squash = new THREE.Group(); // volume-keeping squash
    this.body = new THREE.Group();
    this.holder.add(this.root); this.root.add(this.pivot); this.pivot.add(this.squash); this.squash.add(this.body);
    this.body.position.y = Y0;
    this.glow = { g: 0.22, color: new THREE.Color(), base: 0.22, ctl: [] };
    this.build();
  }

  own(x) { this.disposables.push(x); return x; }

  dispose() {
    this.holder.traverse((o) => { if (o.geometry) o.geometry.dispose(); });
    for (const x of [...this.disposables, ...(this.headOwn || [])]) x.dispose && x.dispose();
    this.disposables = []; this.headOwn = [];
  }

  // body-local radius profile
  R(y) {
    const { r, h } = this.dims;
    if (y <= r) return Math.sqrt(Math.max(0, r * r - (r - y) * (r - y)));
    if (y >= h - r) return Math.sqrt(Math.max(0, r * r - (y - (h - r)) * (y - (h - r))));
    const t = (y - r) / Math.max(1e-6, h - 2 * r);
    return r * (1 + 0.018 * Math.sin(Math.PI * t) ** 2);
  }
  surf(x, y, out = 0) {
    const R = Math.max(1e-4, this.R(y));
    const xx = Math.min(x, R * 0.98);
    const z = Math.sqrt(Math.max(0, R * R - xx * xx));
    const dR = (this.R(y + 0.002) - this.R(y - 0.002)) / 0.004;
    const n = new THREE.Vector3(xx / R, -dR, z / R).normalize();
    const p = new THREE.Vector3(xx, y, z).addScaledVector(n, out);
    return { p, n };
  }
  place(obj, x, y, out = 0) { const { p, n } = this.surf(x, y, out); obj.position.copy(p); obj.quaternion.setFromUnitVectors(Z, n); return obj; }

  // ----- ink contours (Ink Vinyl only) -----
  outlineMaterial() {
    if (!this.outlineMat) this.outlineMat = this.own(new THREE.MeshBasicMaterial({ color: OUTLINE, side: THREE.BackSide }));
    return this.outlineMat;
  }
  inkMesh(mesh, t = LINE) {
    if (this.look !== 'ink' || !mesh.geometry || mesh.userData.noInk || mesh.userData.isOutline) return;
    const m = mesh.material;
    if (!m || m.transparent || m === this.outlineMat) return;
    mesh.updateWorldMatrix(true, false);
    const s = mesh.getWorldScale(new THREE.Vector3());
    // opts.ink: a heavier contour for the small cut (a pal under 56px tall), so its outline still reads.
    const ol = new THREE.Mesh(inflateScaled(mesh.geometry, s.x, s.y, s.z, t * (this.opts.ink || 1)), this.outlineMaterial());
    ol.userData.isOutline = true;
    ol.renderOrder = mesh.renderOrder;
    mesh.add(ol);
  }
  inkGroup(group, t = LINE_PART) {
    if (this.look !== 'ink' || !group) return;
    const meshes = [];
    group.traverse((o) => { if (o.isMesh && !o.userData.isOutline) meshes.push(o); });
    for (const m of meshes) this.inkMesh(m, t);
  }

  build() {
    this.look = this.opts.look || 'ink';
    _activeLook = this.look;
    this.theme = this.opts.theme === 'light' ? 'light' : 'dark';
    this.harness = normalizeHarness(this.opts.harness);
    const c = this.config;
    const shape = SHAPES[c.shape] || SHAPES.classic;
    const { r, h } = shape;
    const s = h * SEAM_AT;
    this.dims = { r, h, s, cy: h - r, k: r / 0.33 };
    this.pal = partPalette(colourHex(c.colour), c.accent || 'comp');
    this.pivot.rotation.set(0, 0, 0);
    this.lean = shape.lean;
    this.shellHex = isToon() ? IVORY : CREAM;
    this.buildShell();
    this.buildFace();
    this.buildLimbs();
    const d0 = this.disposables.length;
    this.headTop = this.buildHead(c.head);
    this.headOwn = this.disposables.splice(d0); // headwear materials, rebuilt on a theme swap
    this.buildEyewear(c.eyewear);
    this.buildAcc(c.acc);
    this.buildFx();
    // pill.dev: the mark floats only when the harness is known (no harness, no borrowed brand)
    if (this.opts.harness) this.buildGlyph();
    this.setExpression(c.face);
  }

  profile(part) {
    const { r, h, s } = this.dims;
    const pts = [];
    if (part === 'lower') {
      const yb = s - GAP - BEVEL;
      for (let i = 0; i <= 28; i++) { const a = -Math.PI / 2 + (i / 28) * (Math.PI / 2); const y = r + r * Math.sin(a); if (y < yb) pts.push(new THREE.Vector2(this.R(y), y)); }
      for (let i = 1; i <= 12; i++) { const y = r + ((yb - r) * i) / 12; if (y > pts[pts.length - 1].y + 1e-4) pts.push(new THREE.Vector2(this.R(y), y)); }
      const Rb = this.R(yb);
      for (let i = 1; i <= 10; i++) { const a = (i / 10) * (Math.PI / 2); pts.push(new THREE.Vector2(Rb - BEVEL + BEVEL * Math.cos(a), yb + BEVEL * Math.sin(a))); }
      pts.push(new THREE.Vector2(Rb - BEVEL - 0.03, s - GAP));
      pts[0].x = 0;
    } else {
      const yb = s + GAP + BEVEL;
      const Rb = this.R(yb);
      pts.push(new THREE.Vector2(Rb - BEVEL - 0.03, s + GAP));
      for (let i = 0; i <= 10; i++) { const a = (1 - i / 10) * (Math.PI / 2); pts.push(new THREE.Vector2(Rb - BEVEL + BEVEL * Math.cos(a), yb - BEVEL * Math.sin(a))); }
      const yc = h - r;
      for (let i = 1; i <= 14; i++) { const y = yb + ((yc - yb) * i) / 14; pts.push(new THREE.Vector2(this.R(y), y)); }
      for (let i = 1; i <= 30; i++) { const a = (i / 30) * (Math.PI / 2); const y = yc + r * Math.sin(a); if (y > pts[pts.length - 1].y + 1e-4) pts.push(new THREE.Vector2(this.R(y), y)); }
      pts[pts.length - 1].x = 0;
    }
    return pts;
  }

  lathe(part) {
    const { h, s } = this.dims;
    const g = new THREE.LatheGeometry(this.profile(part), SEG, Math.PI, TAU);
    const pos = g.attributes.position, uv = g.attributes.uv;
    for (let i = 0; i < pos.count; i++) {
      const y = pos.getY(i);
      uv.setY(i, part === 'lower' ? y / s : (y - s) / (h - s));
    }
    g.computeVertexNormals();
    // the pole vertices sit on degenerate triangles; give them the true axis normal so the inflated
    // ink contour stays a clean cap instead of pinching into a dark speck at the apex
    const nrm = g.attributes.normal, py = part === 'lower' ? -1 : 1;
    for (let i = 0; i < pos.count; i++) if (pos.getX(i) ** 2 + pos.getZ(i) ** 2 < 1e-8) nrm.setXYZ(i, 0, py, 0);
    nrm.needsUpdate = true;
    return g;
  }

  // lower-shell canvas: 1024 across the circumference, height scaled to keep texels square.
  // CanvasTexture flips Y, so canvas row 0 is the seam and the last row is the bottom pole.
  lowerCanvas() {
    const { r, s } = this.dims;
    const W = 1024, H = Math.round((1024 * s) / (TAU * r));
    const cv = document.createElement('canvas'); cv.width = W; cv.height = H;
    return { cv, ctx: cv.getContext('2d'), W, H };
  }

  // Ink Vinyl graphic finishes: each one a visibly different print on the lower shell.
  paintFinish(id) {
    const P = this.pal;
    const { cv, ctx, W, H } = this.lowerCanvas();
    ctx.fillStyle = P.body; ctx.fillRect(0, 0, W, H);
    const ink = P.pattern;
    ctx.fillStyle = ink;
    // the lathe starts at phi = PI (the back), so u = 0.5 (x = W / 2) is the front centre
    const FX = W * 0.5;
    if (id === 'stripe') { ctx.fillRect(FX - 34, 0, 68, H); ctx.fillRect(FX - 60, 0, 11, H); ctx.fillRect(FX + 49, 0, 11, H); }
    if (id === 'band') ctx.fillRect(0, H * 0.14, W, H * 0.16);
    if (id === 'dipped') {
      ctx.fillStyle = mix(P.body, P.light ? '#1a1410' : '#ffffff', P.light ? 0.3 : 0.26); ctx.fillRect(0, H * 0.58, W, H * 0.42);
      ctx.fillStyle = ink; ctx.fillRect(0, H * 0.58 - 4, W, 8);
    }
    if (id === 'dots') {
      // seam to the bottom curve: each row is scaled by the local radius (f = R / r), so dots stay round
      // and evenly spaced where the shell narrows, and every row wraps seamlessly (integer count)
      const { r, s } = this.dims, sp = 26;
      for (let row = 0, y = H * 0.1; y < H; row++) {
        const f = this.R(s * (1 - y / H)) / r;
        if (f < 0.42) break;
        const n = Math.max(6, Math.round(W / (sp / f))), step = W / n;
        for (let i = -1; i <= n; i++) { ctx.beginPath(); ctx.ellipse(i * step + (row % 2) * step / 2, y, 6.4 / f, 6.4 * f, 0, 0, TAU); ctx.fill(); }
        y += sp * 0.86 * f;
      }
    }
    if (id === 'diagonal') { // candy diagonals, an integer count so the wrap seam is invisible
      const n = 12, step = W / n, bw = step * 0.34;
      for (let i = -2; i < n + 2; i++) { const x = i * step; ctx.beginPath(); ctx.moveTo(x, 0); ctx.lineTo(x + bw, 0); ctx.lineTo(x + bw + H * 0.9, H); ctx.lineTo(x + H * 0.9, H); ctx.closePath(); ctx.fill(); }
    }
    if (id === 'ringer') { ctx.fillRect(0, H * 0.1, W, H * 0.045); ctx.fillRect(0, H * 0.2, W, H * 0.045); ctx.fillRect(0, H * 0.62, W, H * 0.045); }
    const tex = this.own(new THREE.CanvasTexture(cv)); tex.colorSpace = THREE.SRGBColorSpace; tex.anisotropy = 8; tex.wrapS = THREE.RepeatWrapping;
    return tex;
  }

  buildShell() {
    const c = this.config, P = this.pal;
    const { r, s } = this.dims;
    const seamFx = { seamY: s, seamW: 0.026, seamK: isToon() ? 0.5 : 0.36 };
    this.upperMat = this.own(porcelain(this.shellHex, { roughness: 0.18, sheen: 0.15, sheenColor: new THREE.Color('#fff8ee'), fx: { ...seamFx, bounceH: 0.2 } }));
    const upper = new THREE.Mesh(this.lathe('upper'), this.upperMat);
    const lowerGeo = this.lathe('lower');
    const lowerMat = this.own(porcelain(P.body, { roughness: 0.24, fx: seamFx }));
    this.lowerMat = lowerMat;
    const finish = c.finish === 'gloss' || c.finish === 'satin' ? 'solid' : c.finish;
    if (finish && finish !== 'solid') { lowerMat.map = this.paintFinish(finish); lowerMat.color.set('#ffffff'); }
    const lower = new THREE.Mesh(lowerGeo, lowerMat);
    this.seamMat = this.own(seamMat(c.seam, P));
    const ring = new THREE.Mesh(new THREE.TorusGeometry(this.R(s) - BEVEL * 0.55, 0.0125 * Math.max(1, r / 0.33), 16, 180), this.seamMat);
    ring.rotation.x = Math.PI / 2; ring.position.y = s;
    this.body.add(upper, lower, ring);
    this.inkMesh(upper, LINE);
    this.inkMesh(lower, LINE);
    this.shell = { upper, lower, ring };
  }

  buildFace() {
    const { h, s, k } = this.dims;
    // eye line sits 58% of the way down the upper cap, as in the tall capsule reference
    this.eyeY = h - 0.58 * (h - s);
    this.eyeX = 0.153 * k;
    this.mouthY = this.eyeY - 0.069 * k + 0.0038;
    const ink = this.own(inkM());
    const eyeMat = this.own(eyeM());
    const white = this.own(new THREE.MeshBasicMaterial({ color: '#ffffff', toneMapped: false }));
    this.inkMat = ink;
    const ballGeo = new THREE.SphereGeometry(1, 40, 28);
    const disc = new THREE.CircleGeometry(1, 24);
    const mkArc = (R, tubeR, arc, centre) => { const g = new THREE.TorusGeometry(R, tubeR, 10, 32, arc); g.rotateZ(centre - arc / 2); return g; };
    const EX = 0.049, EY = 0.062, EZ = 0.024; // obsidian bean
    const onBall = (x, y) => EZ * Math.sqrt(Math.max(0, 1 - (x / EX) ** 2 - (y / EY) ** 2)) + 0.0012;
    this.catch = [{ x: 0.021, y: 0.033, r: 0.0122 }, { x: 0.007, y: 0.017, r: 0.0066 }];
    this.eyes = [-1, 1].map((side) => {
      const g = new THREE.Group();
      const sq = new THREE.Group(); g.add(sq);
      const ball = new THREE.Mesh(ballGeo, eyeMat); ball.scale.set(EX, EY, EZ); sq.add(ball);
      const cl = this.catch.map((q) => { const m = new THREE.Mesh(disc, white); m.scale.setScalar(q.r); m.position.set(q.x, q.y, onBall(q.x, q.y)); sq.add(m); return m; });
      const up = new THREE.Mesh(mkArc(0.034, 0.0085, 2.5, Math.PI / 2), ink); up.position.set(0, -0.02, 0.004);
      const down = new THREE.Mesh(mkArc(0.031, 0.008, 2.3, -Math.PI / 2), ink); down.position.set(0, 0.018, 0.004);
      const brow = new THREE.Mesh(new THREE.CapsuleGeometry(0.006, 0.032, 4, 10), ink); brow.rotation.z = Math.PI / 2; brow.position.set(0, 0.088, 0.002);
      const browG = new THREE.Group(); browG.add(brow);
      g.add(up, down, browG);
      this.body.add(g);
      return { side, g, sq, ball, cl, up, down, browG, brow };
    });
    this.mouth = new THREE.Group();
    const M = {};
    M.smile = new THREE.Mesh(bendCyl(mkArc(0.066, 0.0038, 1.56, -Math.PI / 2), this.R(this.mouthY)), ink); M.smile.position.y = 0.066;
    M.smallsmile = new THREE.Mesh(mkArc(0.03, 0.0052, 1.6, -Math.PI / 2), ink); M.smallsmile.position.y = 0.024;
    M.neutral = new THREE.Mesh(new THREE.CapsuleGeometry(0.0054, 0.022, 4, 8), ink); M.neutral.rotation.z = Math.PI / 2;
    M.o = new THREE.Mesh(ballGeo, ink); M.o.scale.set(0.011, 0.0135, 0.006);
    M.cat = new THREE.Group();
    for (const sx of [-1, 1]) { const a = new THREE.Mesh(mkArc(0.0125, 0.0052, 2.7, -Math.PI / 2), ink); a.position.set(sx * 0.0122, 0.008, 0); M.cat.add(a); }
    const grinGeo = new THREE.CircleGeometry(0.026, 28, Math.PI, Math.PI); grinGeo.scale(1, 0.85, 1);
    M.grin = new THREE.Mesh(grinGeo, ink); M.grin.position.set(0, 0.008, 0.003);
    for (const k2 in M) { M[k2].visible = false; this.mouth.add(M[k2]); }
    this.mouths = M;
    this.place(this.mouth, 0, this.mouthY, 0.002);
    this.body.add(this.mouth);
    this.eyeLook = { x: 0, y: 0 };
    this.placeEyes(0, 0);
  }

  placeEyes(lx, ly) {
    for (const e of this.eyes) this.place(e.g, e.side * this.eyeX + lx * 0.024, this.eyeY + ly * 0.018, -0.01);
  }

  buildLimbs() {
    const { s, k } = this.dims;
    const sph = new THREE.SphereGeometry(1, 32, 24);
    this.limbMat = this.own(porcelain(this.shellHex, { roughness: 0.18, fx: { grainScale: 9 } }));
    this.footMat = this.own(porcelain(this.shellHex, { roughness: 0.18, fx: { grainScale: 9, seamY: 1.0, seamW: 0.5, seamK: 0.3 } }));
    this.armTilt = 0.32;
    this.arms = [-1, 1].map((side) => {
      const ya = s - 0.125 * k;
      const m = new THREE.Mesh(sph, this.limbMat);
      m.scale.set(0.06 * k, 0.10 * k, 0.058 * k);
      m.position.set(side * (this.R(ya) + 0.045 * k), ya, 0.02);
      m.rotation.z = side * this.armTilt;
      this.body.add(m);
      this.inkMesh(m, 0.0072);
      return m;
    });
    this.armBase = this.arms.map((a) => a.position.clone());
    this.feet = [-1, 1].map((side) => {
      const f = new THREE.Mesh(sph, this.footMat);
      f.scale.set(0.092 * k, 0.06, 0.10 * k);
      f.position.set(side * 0.152 * k, -Y0 + 0.06, 0.035);
      this.body.add(f);
      this.inkMesh(f, 0.0072);
      return f;
    });
  }

  // ----- headwear: returns the true top height above the body bottom (measured from the geometry) -----
  buildHead(id) {
    const P = this.pal, { r, h, cy, k } = this.dims;
    const g = new THREE.Group(); this.body.add(g); this.headG = g;
    const sph = (rad, ...a) => new THREE.SphereGeometry(rad, 64, 32, ...a);
    // dome frame: origin at the head-sphere centre, so a rotation never lifts a rim off the dome
    const dome = (tilt = 0) => { const d = new THREE.Group(); d.position.y = cy; d.rotation.z = tilt; g.add(d); return d; };
    const capY = (rad) => Math.sqrt(Math.max(1e-5, r * r - rad * rad)); // dome height where the head has radius `rad`
    const headR = (y) => Math.sqrt(Math.max(1e-5, r * r - y * y)); // head radius at dome height y
    const add = (parent, ...m) => { parent.add(...m); return m[0]; };
    if (id === 'none') return h;
    // headwear colours, guarded against the ivory head and the active stage
    const safe = (hex) => hatSafe(hex, this.shellHex, this.theme);
    const A = safe(P.acc), AS = safe(P.accSoft), AD = safe(P.accDeep);

    if (id === 'beanie') {
      const d = dome(-0.05);
      const knit = this.own(fabric(A));
      knit.side = THREE.DoubleSide;
      const th = 0.95, Rc = r + 0.014;
      add(d, new THREE.Mesh(sph(Rc, 0, TAU, 0, th), knit));
      const ey = Rc * Math.cos(th), ch = 0.064 * k, cy0 = ey - 0.012;
      // a near-straight cuff standing just proud of the knit dome at its top edge (no flare, no
      // near-tangent intersection) with a gentle 1% rib, so the contour stays one clean line
      const cBot = headR(cy0 - ch / 2) + 0.012;
      const cTop = Math.max(headR(cy0 + ch / 2), Math.sqrt(Math.max(0, Rc * Rc - (cy0 + ch / 2) ** 2))) + 0.008;
      const cg = new THREE.CylinderGeometry(Math.max(cTop, cBot - 0.012), cBot, ch, 160, 3, true);
      const p = cg.attributes.position;
      for (let i = 0; i < p.count; i++) { const x = p.getX(i), z = p.getZ(i); const a = Math.atan2(x, z); const f = 1 + 0.01 * (0.5 + 0.5 * Math.cos(a * 40)); p.setX(i, x * f); p.setZ(i, z * f); }
      cg.computeVertexNormals();
      const cuff = add(d, new THREE.Mesh(cg, knit)); cuff.position.y = cy0;
      const pom = add(d, new THREE.Mesh(sph(0.05 * k), this.own(fabric(AS)))); pom.position.y = Rc + 0.034 * k;
    } else if (id === 'headphones') {
      const d = dome(0);
      const bandR = r + 0.03 * k;
      add(d, new THREE.Mesh(new THREE.TorusGeometry(bandR, 0.017 * k, 12, 72, Math.PI), this.own(vinyl(P.ink, { roughness: 0.3 }))));
      const cupM = this.own(porcelain(A));
      const padM = this.own(satinM(P.ink));
      for (const sx of [-1, 1]) {
        const pad = add(d, new THREE.Mesh(new THREE.TorusGeometry(0.056 * k, 0.014 * k, 10, 36), padM)); pad.rotation.y = Math.PI / 2; pad.position.x = sx * (r + 0.006);
        const cup = add(d, new THREE.Mesh(sph(1), cupM)); cup.scale.set(0.034 * k, 0.074 * k, 0.074 * k); cup.position.x = sx * (r + 0.006 + 0.014 * k + 0.028 * k);
      }
    } else if (id === 'hardhat') {
      const d = dome(-0.04);
      const m = this.own(porcelain(distinct('#F2BE2E', P.body, '#F6F1E6'), { roughness: 0.26 }));
      const th = 1.12, Rc = r + 0.02;
      add(d, new THREE.Mesh(sph(Rc, 0, TAU, 0, th), m));
      const rimY = Rc * Math.cos(th), rimR = Rc * Math.sin(th);
      const brim = add(d, new THREE.Mesh(new THREE.TorusGeometry(rimR + 0.012 * k, 0.022 * k, 14, 72), m));
      brim.rotation.x = Math.PI / 2; brim.scale.set(1, 1.1, 0.45); brim.position.set(0, rimY, 0.01);
      const band = add(d, new THREE.Mesh(new THREE.CylinderGeometry(headR(rimY + 0.014) + 0.004, headR(rimY - 0.01) + 0.004, 0.024, 72, 1, true), this.own(satinM(P.ink))));
      band.position.y = rimY + 0.002; band.material.side = THREE.DoubleSide;
      const ridgeG = new THREE.TorusGeometry(Rc + 0.004, 0.019 * k, 10, 40, 1.7); ridgeG.rotateZ(Math.PI / 2 - 0.85); ridgeG.rotateY(Math.PI / 2);
      add(d, new THREE.Mesh(ridgeG, m));
    } else if (id === 'sprout') {
      const leafC = distinct('#6CBF4E', P.body, '#C6DE62');
      const stemM = this.own(vinyl(mix(leafC, '#2f5a1f', 0.35)));
      const leafM = this.own(porcelain(leafC, { roughness: 0.3 }));
      const top = h - 0.006;
      const pts = [new THREE.Vector3(0, top, 0), new THREE.Vector3(0.006 * k, top + 0.05 * k, 0), new THREE.Vector3(-0.004 * k, top + 0.1 * k, 0.004)];
      add(g, new THREE.Mesh(tube(pts, 0.0095 * k, 24), stemM)); capTubeEnds(g, pts, 0.0095 * k, stemM);
      for (const sx of [-1, 1]) {
        const leaf = add(g, new THREE.Mesh(sph(1), leafM)); leaf.scale.set(0.06 * k, 0.013 * k, 0.03 * k);
        leaf.position.set(sx * 0.052 * k, top + (0.112 + (sx > 0 ? 0.006 : 0)) * k, 0.004); leaf.rotation.set(0, sx * 0.2, sx * 0.42);
      }
    } else if (id === 'beret') {
      // a concentric felt pillow: hugs the dome at its rim, puffs and overhangs, then drapes by tilting
      // about the dome centre, so the lip stays on the head on every side.
      const d = dome(-0.26);
      const m = this.own(fabric(A));
      const th = 1.04;
      const geo = new THREE.SphereGeometry(1, 80, 30, 0, TAU, 0, th);
      const p = geo.attributes.position, v = new THREE.Vector3();
      for (let i = 0; i < p.count; i++) {
        v.fromBufferAttribute(p, i).normalize();
        const t = Math.acos(THREE.MathUtils.clamp(v.y, -1, 1)) / th;
        const b = t < 0.8 ? k * (0.026 + 0.058 * (t / 0.8) ** 2) : k * 0.084 * Math.sqrt(Math.max(0, 1 - (t - 0.8) / 0.2));
        v.multiplyScalar(r + 0.006 + b);
        p.setXYZ(i, v.x, v.y, v.z);
      }
      geo.computeVertexNormals();
      add(d, new THREE.Mesh(geo, m));
      const nub = add(d, new THREE.Mesh(new THREE.CapsuleGeometry(0.008 * k, 0.016 * k, 4, 8), m)); nub.position.y = r + 0.006 + 0.026 * k + 0.012 * k;
    } else if (id === 'visorcap') {
      const d = dome(0);
      const m = this.own(porcelain(A, { roughness: 0.3 }));
      // the bill takes a clear value contrast to the crown (deep tone on light caps, pale on dark ones)
      const billM = this.own(porcelain(safe(lum(A) > 0.28 ? mix(A, '#1a1410', 0.5) : mix(A, '#ffffff', 0.62)), { roughness: 0.3 }));
      const th = 1.1, Rc = r + 0.016;
      add(d, new THREE.Mesh(sph(Rc, 0, TAU, 0, th), m));
      const rimY = Rc * Math.cos(th), rimR = Rc * Math.sin(th);
      const rim = add(d, new THREE.Mesh(new THREE.TorusGeometry(rimR, 0.011 * k, 10, 72), m)); rim.rotation.x = Math.PI / 2; rim.position.y = rimY;
      // the bill hinges where it leaves the rim (not at the head axis), so its 0.17 rad droop shows
      // without the long tip dropping over the brows or eyewear
      const hinge = add(d, new THREE.Group()); hinge.position.set(0, rimY + 0.003, rimR * 0.9); hinge.rotation.x = 0.17;
      const bill = add(hinge, new THREE.Mesh(new THREE.CylinderGeometry(rimR + 0.004, rimR + 0.004, 0.016 * k, 48, 1, false, -0.95, 1.9), billM));
      bill.scale.set(1, 1, 1.8); bill.position.z = -rimR * 0.9;
      const btn = add(d, new THREE.Mesh(sph(0.02 * k), m)); btn.position.y = Rc;
    } else if (id === 'antennae') {
      const d = dome(0);
      const stalkM = this.own(vinyl(P.ink, { roughness: 0.3 }));
      const ballM = this.own(porcelain(A));
      for (const sx of [-1, 1]) {
        const a = 0.42 * sx;
        const n = new THREE.Vector3(Math.sin(a), Math.cos(a), 0);
        const base = n.clone().multiplyScalar(r * 0.98);
        const st = add(d, new THREE.Mesh(new THREE.CapsuleGeometry(0.0105 * k, 0.1 * k, 4, 10), stalkM)); st.position.copy(base).addScaledVector(n, 0.06 * k); st.rotation.z = -a;
        // a low socket dome seats each stalk, so its contour reads as one clean ring, not speckles
        const sock = add(d, new THREE.Mesh(sph(1, 0, TAU, 0, Math.PI / 2), stalkM)); sock.scale.set(0.024 * k, 0.012 * k, 0.024 * k);
        sock.position.copy(n).multiplyScalar(r - 0.002); sock.rotation.z = -a;
        const ball = add(d, new THREE.Mesh(sph(0.033 * k), ballM)); ball.position.copy(base).addScaledVector(n, 0.135 * k);
      }
    } else if (id === 'ears') {
      const d = dome(0);
      const earHex = safe(contrasty(A, this.shellHex) ? A : P.body);
      const m = this.own(porcelain(earHex, { roughness: 0.24 }));
      const inner = this.own(porcelain(lum(earHex) > 0.3 ? mix(earHex, '#1a1410', 0.3) : mix(earHex, '#FFE6DA', 0.45), { roughness: 0.3 }));
      for (const sx of [-1, 1]) {
        const a = 0.66 * sx;
        const n = new THREE.Vector3(Math.sin(a), Math.cos(a), 0);
        // a sculpted ear: a thick shell standing proud of the dome with a raised inner pad on its face,
        // so it keeps real depth at side angles instead of reading as a flat disc
        const ear = new THREE.Group(); ear.position.copy(n).multiplyScalar(r * 1.015); ear.rotation.z = -a; d.add(ear);
        const e = new THREE.Mesh(sph(1), m); e.scale.set(0.074 * k, 0.094 * k, 0.066 * k); ear.add(e);
        const pad = new THREE.Mesh(sph(1), inner); pad.scale.set(0.044 * k, 0.058 * k, 0.024 * k); pad.position.set(0, 0.018 * k, 0.05 * k); ear.add(pad);
      }
    } else if (id === 'chef') {
      const d = dome(-0.04);
      const m = this.own(satinM('#FBFAF6', { roughness: 0.5 }));
      const br = r * 0.76;
      const yb = capY(br); // the band's lower edge sits exactly where the dome has the band's radius
      const bh = 0.11 * k;
      const band = add(d, new THREE.Mesh(new THREE.CylinderGeometry(br * 1.04, br + 0.003, bh, 72, 1, true), m)); band.position.y = yb + bh / 2 - 0.004;
      band.material.side = THREE.DoubleSide;
      // piping stands clear of the flared band wall (no near-tangent contour speckle)
      const py = yb + 0.022 * k, bandAt = br + 0.003 + (br * 0.04 - 0.003) * ((py - (yb - 0.004)) / bh);
      const piping = add(d, new THREE.Mesh(new THREE.TorusGeometry(bandAt + 0.0075 * k, 0.0095 * k, 10, 96), this.own(satinM(A)))); piping.rotation.x = Math.PI / 2; piping.position.y = py;
      const q = br / 0.25; // puff layout scales with the band, not with a fixed head size
      const puffs = [[0, 0.15, 0, 0.13], [0.1, 0.12, 0.03, 0.1], [-0.1, 0.12, 0.03, 0.1], [0.04, 0.12, -0.1, 0.1], [-0.05, 0.12, -0.09, 0.095], [0, 0.11, 0.1, 0.095]];
      for (const [x, y, z, rad] of puffs) { const pf = add(d, new THREE.Mesh(sph(rad * q), m)); pf.position.set(x * q, yb + bh * 0.62 + (y - 0.1) * q, z * q); }
    } else if (id === 'wizard') {
      const d = dome(-0.08);
      const m = this.own(satinM(A));
      const Rb = 0.19 * k, ch = 0.36 * k;
      const yb = capY(Rb) - 0.004;
      const cg = new THREE.ConeGeometry(Rb + 0.006, ch, 64, 12, true);
      const p = cg.attributes.position;
      for (let i = 0; i < p.count; i++) { const t = (p.getY(i) + ch / 2) / ch; p.setX(i, p.getX(i) + t * t * 0.07 * k); }
      cg.computeVertexNormals();
      m.side = THREE.DoubleSide;
      const cone = add(d, new THREE.Mesh(cg, m)); cone.position.y = yb + ch / 2;
      const brim = add(d, new THREE.Mesh(new THREE.TorusGeometry(Rb + 0.006, 0.02 * k, 12, 64), this.own(satinM(AD)))); brim.rotation.x = Math.PI / 2; brim.position.y = yb + 0.006;
      const star = add(d, new THREE.Mesh(sph(0.022 * k), this.own(goldM()))); star.position.set(0.07 * k, yb + ch + 0.004, 0);
    } else if (id === 'halo') {
      // a low ring hovering just over the dome, tipped back so the Crown Halo glyph floats clear above it
      const hc = safe(mix(P.acc, '#ffffff', 0.3));
      const m = this.own(porcelain(hc, { emissive: new THREE.Color(mix(hc, '#ffffff', 0.4)), emissiveIntensity: 0.18 }));
      const t = add(g, new THREE.Mesh(new THREE.TorusGeometry(0.17 * k, 0.019 * k, 18, 80), m)); t.rotation.x = Math.PI / 2 - 0.3; t.position.set(0, h + 0.055 * k, -0.035 * k);
    } else if (id === 'crown') {
      // the base circle (radius R0) seats where the dome has exactly that radius; the jaunty tilt
      // rotates about the dome centre, so the whole rim stays flush with zero gap and zero clipping.
      const d = dome(-0.025);
      const gold = this.own(goldM());
      gold.side = THREE.DoubleSide;
      const R0 = 0.195 * k, bh = 0.062 * k;
      const yb = capY(R0) - 0.004;
      const band = add(d, new THREE.Mesh(new THREE.CylinderGeometry(R0 * 1.06, R0, bh, 72, 1, true), gold)); band.position.y = yb + bh / 2;
      const rim = add(d, new THREE.Mesh(new THREE.TorusGeometry(R0 + 0.002, 0.012 * k, 10, 72), gold)); rim.rotation.x = Math.PI / 2; rim.position.y = yb + 0.007 * k;
      const top = add(d, new THREE.Mesh(new THREE.TorusGeometry(R0 * 1.06, 0.008 * k, 8, 72), gold)); top.rotation.x = Math.PI / 2; top.position.y = yb + bh;
      const gemM = this.own(porcelain(contrasty(A, '#EDB63A') ? A : '#D2463C', { roughness: 0.2 }));
      for (let i = 0; i < 5; i++) {
        const a = (i / 5) * TAU;
        const Rp = R0 * 1.06;
        const cone = add(d, new THREE.Mesh(new THREE.ConeGeometry(0.03 * k, 0.07 * k, 16), gold)); cone.position.set(Math.sin(a) * Rp, yb + bh + 0.035 * k, Math.cos(a) * Rp);
        const ball = add(d, new THREE.Mesh(sph(0.016 * k), gold)); ball.position.set(Math.sin(a) * Rp, yb + bh + 0.078 * k, Math.cos(a) * Rp);
        const gem = add(d, new THREE.Mesh(sph(0.013 * k), gemM)); gem.scale.set(1, 1, 0.55); gem.position.set(Math.sin(a) * (Rp + 0.004), yb + bh * 0.5, Math.cos(a) * (Rp + 0.004)); gem.rotation.y = a;
      }
    }
    this.inkGroup(g);
    // true top: measured from every vertex (tilts, puffs, poms, sprout leaves, crown balls, wizard tip)
    this.holder.updateMatrixWorld(true);
    const box = new THREE.Box3().setFromObject(g, true);
    return Math.max(h, box.max.y - Y0);
  }

  buildEyewear(id) {
    if (id === 'none') return;
    const P = this.pal, { k } = this.dims;
    const g = new THREE.Group(); this.body.add(g); this.eyewearG = g;
    const eyeAt = (side, dy = 0, out = 0.035) => this.surf(side * this.eyeX, this.eyeY + dy, out);
    const templeArm = (side, rad, dy, mat, startX) => {
      const pts = [];
      const Rr = this.R(this.eyeY + dy) + 0.012;
      const a0 = Math.asin(Math.min(0.97, startX / Rr)), a1 = 1.42;
      // the back half of each arm sinks into the head, so no stub pokes past the far silhouette at 3/4
      for (let i = 0; i <= 10; i++) {
        const t = i / 10, a = a0 + (a1 - a0) * t;
        const rr = Rr - (t > 0.3 ? ((t - 0.3) / 0.7) * (0.016 + rad) : 0);
        pts.push(new THREE.Vector3(side * Math.sin(a) * rr, this.eyeY + dy + 0.008, Math.cos(a) * rr));
      }
      g.add(new THREE.Mesh(tube(pts, rad, 24), mat));
    };
    const bridge = (mat, rad, ringR) => {
      const L = eyeAt(-1, 0, 0.035), Rr = eyeAt(1, 0, 0.035), C = this.surf(0, this.eyeY + 0.012, 0.03);
      const a = L.p.clone().add(new THREE.Vector3(ringR * 0.95, 0.004, 0)), b = Rr.p.clone().add(new THREE.Vector3(-ringR * 0.95, 0.004, 0));
      g.add(new THREE.Mesh(tube([a, C.p, b], rad, 16), mat));
    };
    if (id === 'round' || id === 'hex') {
      const mat = this.own(id === 'round' ? vinyl(SOFT_INK, { roughness: 0.25 }) : porcelain(P.acc));
      const ringR = id === 'round' ? 0.07 : 0.074;
      for (const side of [-1, 1]) {
        const geo = id === 'round' ? new THREE.TorusGeometry(ringR, 0.0078, 12, 56) : new THREE.TorusGeometry(ringR, 0.0095, 10, 6);
        if (id === 'hex') geo.rotateZ(Math.PI / 6);
        const ring = new THREE.Mesh(geo, mat);
        const { p, n } = eyeAt(side, 0, 0.035); ring.position.copy(p); ring.quaternion.setFromUnitVectors(Z, n);
        g.add(ring);
        templeArm(side, 0.0062, 0.005, mat, this.eyeX + ringR);
      }
      bridge(mat, 0.0068, ringR);
      if (id === 'hex') this.inkGroup(g, 0.0042);
      return;
    }
    if (id === 'scholar') {
      const mat = this.own(porcelain(P.accDeep, { roughness: 0.22 }));
      const W = 0.152, H = 0.128, R = 0.04;
      for (const side of [-1, 1]) {
        const sh = new THREE.Shape();
        const rr = (s, w, h, r) => { s.moveTo(-w / 2 + r, -h / 2); s.lineTo(w / 2 - r, -h / 2); s.quadraticCurveTo(w / 2, -h / 2, w / 2, -h / 2 + r); s.lineTo(w / 2, h / 2 - r); s.quadraticCurveTo(w / 2, h / 2, w / 2 - r, h / 2); s.lineTo(-w / 2 + r, h / 2); s.quadraticCurveTo(-w / 2, h / 2, -w / 2, h / 2 - r); s.lineTo(-w / 2, -h / 2 + r); s.quadraticCurveTo(-w / 2, -h / 2, -w / 2 + r, -h / 2); };
        rr(sh, W, H, R);
        const hole = new THREE.Path(); rr(hole, W - 0.034, H - 0.032, R * 0.7); sh.holes.push(hole);
        const geo = new THREE.ExtrudeGeometry(sh, { depth: 0.008, bevelEnabled: true, bevelThickness: 0.005, bevelSize: 0.005, bevelSegments: 3, curveSegments: 12 });
        geo.translate(0, 0, -0.004);
        const f = new THREE.Mesh(geo, mat);
        const { p, n } = eyeAt(side, 0, 0.034); f.position.copy(p); f.quaternion.setFromUnitVectors(Z, n);
        g.add(f);
        templeArm(side, 0.009, 0.02, mat, this.eyeX + W / 2);
      }
      bridge(mat, 0.0095, W / 2);
      return;
    }
    if (id === 'monocle') {
      const mat = this.own(metal('#D9DCE0', 0.12));
      const ring = new THREE.Mesh(new THREE.TorusGeometry(0.072, 0.0088, 12, 56), mat);
      const { p, n } = eyeAt(1, 0, 0.036); ring.position.copy(p); ring.quaternion.setFromUnitVectors(Z, n);
      g.add(ring);
      const { s } = this.dims;
      const pts = [p.clone().add(new THREE.Vector3(0.02, -0.068, 0)), this.surf(this.eyeX + 0.06, this.eyeY - 0.12, 0.012).p, this.surf(this.eyeX + 0.1, s + 0.05, 0.012).p, this.surf(this.R(s) * 0.86, s + 0.022, 0.01).p];
      g.add(new THREE.Mesh(tube(pts, 0.0038, 40), mat));
      return;
    }
    if (id === 'goggles') {
      // the lens rims sit clear above the brows and the strap is a frustum that follows the dome slope
      const lensR = 0.052, rimT = 0.014;
      const yg = this.eyeY + 0.088 + 0.006 + lensR + rimT * 0.6;
      const strapM = this.own(satinM(P.ink));
      strapM.side = THREE.DoubleSide;
      const rimM = this.own(porcelain(P.acc, { roughness: 0.26 }));
      const lensM = this.own(new THREE.MeshPhysicalMaterial({ color: '#F7B54A', roughness: 0.05, clearcoat: 1, transparent: true, opacity: 0.78, metalness: 0.1 }));
      const sh = 0.034;
      const strap = new THREE.Mesh(new THREE.CylinderGeometry(this.R(yg + sh / 2) + 0.006, this.R(yg - sh / 2) + 0.006, sh, 96, 1, true), strapM); strap.position.y = yg;
      g.add(strap);
      for (const side of [-1, 1]) {
        const { p, n } = this.surf(side * 0.078 * k, yg, 0.022);
        const grp = new THREE.Group(); grp.position.copy(p); grp.quaternion.setFromUnitVectors(Z, n);
        const rim = new THREE.Mesh(new THREE.TorusGeometry(lensR, rimT, 12, 40), rimM);
        const lens = new THREE.Mesh(new THREE.SphereGeometry(lensR, 24, 12, 0, TAU, 0, 0.9), lensM); lens.rotation.x = Math.PI / 2; lens.scale.set(1, 0.5, 1); lens.position.z = -0.004;
        const cup = new THREE.Mesh(new THREE.CylinderGeometry(0.058, 0.062, 0.03, 32), rimM); cup.rotation.x = Math.PI / 2; cup.position.z = -0.014;
        grp.add(cup, rim, lens); g.add(grp);
      }
      this.inkGroup(g, 0.0048);
      return;
    }
    if (id === 'visor') {
      // the mouth drops clear below the lower visor rail (rail bottom at eyeY - 0.0685; the tallest
      // mouth reaches +0.023 above its origin), so every expression reads under the glass
      const my = Math.min(this.mouthY, this.eyeY - 0.06 - 0.0085 - 0.006 - 0.024);
      if (my < this.mouthY) { this.mouthY = my; this.place(this.mouth, 0, my, 0.002); }
      const Rv = this.R(this.eyeY) + 0.03;
      const m = this.own(new THREE.MeshPhysicalMaterial({ color: '#16242a', roughness: 0.04, clearcoat: 1, clearcoatRoughness: 0.02, metalness: 0.3, transparent: true, opacity: 0.42, side: THREE.DoubleSide, depthWrite: false }));
      const vis = new THREE.Mesh(new THREE.CylinderGeometry(Rv, Rv, 0.12, 72, 1, true, -1.08, 2.16), m); vis.position.y = this.eyeY + 0.004;
      vis.renderOrder = 2;
      const rimM = this.own(porcelain(P.acc, { roughness: 0.25 }));
      g.add(vis);
      for (const dy of [-0.06, 0.066]) {
        const pts = []; for (let i = 0; i <= 20; i++) { const a = -1.08 + 2.16 * (i / 20); pts.push(new THREE.Vector3(Math.sin(a) * Rv, this.eyeY + dy, Math.cos(a) * Rv)); }
        g.add(new THREE.Mesh(tube(pts, 0.0085, 40), rimM)); capTubeEnds(g, pts, 0.0085, rimM);
      }
      this.inkGroup(g, 0.0042);
    }
  }

  buildAcc(id) {
    if (id === 'none') return;
    const P = this.pal, { s, k } = this.dims;
    const g = new THREE.Group(); this.body.add(g); this.accG = g;
    if (id === 'scarf') {
      const knit = this.own(fabric(P.acc));
      const Rs = this.R(s) + 0.024;
      const tg = new THREE.TorusGeometry(Rs, 0.04, 20, 140);
      const p = tg.attributes.position;
      for (let i = 0; i < p.count; i++) { const x = p.getX(i), y = p.getY(i); const a = Math.atan2(y, x); const f = 1 + 0.012 * Math.cos(a * 60); p.setX(i, x * f); p.setY(i, y * f); }
      tg.computeVertexNormals();
      const ring = new THREE.Mesh(tg, knit); ring.rotation.x = Math.PI / 2 + 0.06; ring.scale.set(1, 1, 0.74); ring.position.y = s + 0.004;
      const tail = new THREE.Mesh(new THREE.CapsuleGeometry(0.028, 0.11, 6, 16), knit); tail.scale.set(1.25, 1, 0.5);
      const { p: tp, n } = this.surf(this.R(s - 0.13) * 0.5, s - 0.13, 0.03); tail.position.copy(tp); tail.quaternion.setFromUnitVectors(Z, n); tail.rotateZ(0.22);
      g.add(ring, tail);
    } else if (id === 'bowtie') {
      const m = this.own(porcelain(P.acc, { roughness: 0.22 }));
      const grp = new THREE.Group(); this.place(grp, 0, s - 0.004, 0.016);
      const knot = new THREE.Mesh(new THREE.SphereGeometry(1, 24, 16), m); knot.scale.set(0.024, 0.022, 0.018);
      grp.add(knot);
      for (const sx of [-1, 1]) { const w = new THREE.Mesh(new THREE.SphereGeometry(1, 32, 20), m); w.scale.set(0.05, 0.034, 0.018); w.position.set(sx * 0.05, 0, -0.006); w.rotation.z = sx * 0.28; grp.add(w); }
      g.add(grp);
    } else if (id === 'jetpack') {
      const m = this.own(porcelain(P.acc, { roughness: 0.22 }));
      const noz = this.own(metal('#D7D9DC', 0.15));
      const ya = s * 0.78, zb = -(this.R(ya) + 0.045);
      const plateG = bendCyl(roundBox(0.2 * k, 0.2, 0.03, 0.05), this.R(ya) + 0.02); plateG.rotateY(Math.PI);
      const plate = new THREE.Mesh(plateG, m); plate.position.set(0, ya, -(this.R(ya) + 0.006));
      g.add(plate);
      for (const sx of [-1, 1]) {
        const tank = new THREE.Mesh(new THREE.CapsuleGeometry(0.055, 0.13, 10, 24), m); tank.position.set(sx * 0.064 * k, ya + 0.01, zb);
        const nz = new THREE.Mesh(new THREE.CylinderGeometry(0.032, 0.044, 0.04, 24), noz); nz.position.set(sx * 0.064 * k, ya - 0.125, zb);
        g.add(tank, nz);
      }
      // harness strap riding the waist seam from the pack round to the front, so the pack reads as worn
      const strapM = this.own(satinM(P.ink));
      const ys = s + 0.016, Rst = this.R(ys) + 0.011;
      const strap = new THREE.Mesh(new THREE.TorusGeometry(Rst, 0.0075, 10, 160), strapM); strap.rotation.x = Math.PI / 2; strap.position.y = ys;
      g.add(strap);
      const buckle = new THREE.Mesh(roundBox(0.03, 0.022, 0.008, 0.005), this.own(metal('#C9A458', 0.3)));
      this.place(buckle, 0, ys, 0.012); g.add(buckle);
    } else if (id === 'capelet') {
      // a back-hung cape: a slim collar on the seam, the cape swept only across the back between the
      // arms (phi from +113 to +247 degrees), so it can never pierce or hide an arm on any silhouette.
      const m = this.own(satinM(P.acc));
      m.side = THREE.DoubleSide;
      const collar = new THREE.Mesh(new THREE.TorusGeometry(this.R(s + 0.012) + 0.008, 0.012, 10, 120), m);
      collar.rotation.x = Math.PI / 2; collar.position.y = s + 0.014;
      // flare scales with the silhouette and the sweep stays behind the arms (phi 120 to 240 degrees)
      const prof = [[s + 0.02, 0.006], [s - 0.02, 0.018], [s - 0.09, 0.034], [s - 0.17, 0.05], [s - 0.235, 0.062], [s - 0.25, 0.057]];
      const pts = prof.map(([y, off]) => new THREE.Vector2(this.R(y) + off * k, y));
      const span = Math.PI - 1.04;
      const cape = new THREE.Mesh(new THREE.LatheGeometry(pts, 64, Math.PI / 2 + 0.52, span), m);
      const clasp = new THREE.Mesh(new THREE.SphereGeometry(0.016, 16, 12), this.own(goldM()));
      this.place(clasp, 0, s + 0.014, 0.018);
      g.add(collar, cape, clasp);
    } else if (id === 'pouch') {
      const beltM = this.own(satinM(P.ink));
      const pm = this.own(satinM(P.acc));
      const yb = s - 0.075;
      const belt = new THREE.Mesh(new THREE.TorusGeometry(this.R(yb) + 0.003, 0.0095, 10, 128), beltM); belt.rotation.x = Math.PI / 2; belt.position.y = yb;
      const a = 0.62, yp = yb - 0.058;
      const Rp = this.R(yp);
      const grp = new THREE.Group();
      grp.position.set(Math.sin(a) * (Rp + 0.026), yp, Math.cos(a) * (Rp + 0.026)); grp.rotation.y = a;
      const body = new THREE.Mesh(roundBox(0.1, 0.085, 0.05, 0.022), pm);
      const flap = new THREE.Mesh(roundBox(0.104, 0.038, 0.054, 0.016), this.own(satinM(P.accDeep))); flap.position.set(0, 0.028, 0.004);
      const snap = new THREE.Mesh(new THREE.SphereGeometry(0.009, 12, 8), this.own(metal('#C9A458', 0.3))); snap.position.set(0, 0.016, 0.032);
      grp.add(body, flap, snap);
      g.add(belt, grp);
    } else if (id === 'lanyard') {
      const cord = this.own(satinM(P.acc));
      const card = this.own(porcelain('#FBFAF6', { roughness: 0.3 }));
      const yc = s * 0.5;
      // one continuous cord: down the left front to the card, up the right, and round the back of the
      // neck just above the seam bevel, so it stays unbroken from every angle
      const yn = s + 0.03, Rn = this.R(yn) + 0.0062;
      const front = (sx) => [this.surf(sx * 0.012, yc + 0.072, 0.022).p, this.surf(sx * 0.05, yc + 0.1, 0.018).p, this.surf(sx * 0.16 * k, s - 0.07, 0.01).p];
      const neck = [];
      for (let i = 0; i <= 24; i++) { const a = 1.15 + (i / 24) * (TAU - 2.3); neck.push(new THREE.Vector3(Math.sin(a) * Rn, yn, Math.cos(a) * Rn)); }
      const loop = [...front(1), ...neck, ...front(-1).reverse()];
      g.add(new THREE.Mesh(tube(loop, 0.0052, 160), cord)); capTubeEnds(g, [loop[0], loop[loop.length - 1]], 0.0052, cord);
      const cg = new THREE.Group(); this.place(cg, 0, yc, 0.024);
      const c = new THREE.Mesh(bendCyl(roundBox(0.1, 0.13, 0.012, 0.016), this.R(yc) + 0.02), card);
      const strip = new THREE.Mesh(bendCyl(roundBox(0.1, 0.03, 0.014, 0.012), this.R(yc) + 0.02), cord); strip.position.y = 0.05;
      cg.add(c, strip); g.add(cg);
    } else if (id === 'collar') {
      const m = this.own(porcelain(P.acc, { roughness: 0.2 }));
      m.side = THREE.DoubleSide;
      const prof = [[s + 0.018, 0.002], [s + 0.004, 0.014], [s - 0.02, 0.03], [s - 0.05, 0.056], [s - 0.064, 0.06], [s - 0.07, 0.05]];
      const pts = prof.map(([y, off]) => new THREE.Vector2(this.R(y) + off, y));
      g.add(new THREE.Mesh(new THREE.LatheGeometry(pts, 112, 0.2, TAU - 0.4), m));
    }
    this.inkGroup(g);
  }

  // ----- Crown Halo harness glyph -----
  harnessHex() { return haloHex(this.harness, this.theme); }

  // The official mark floats above the head (true top + breathing room) over a soft brand-tinted
  // radial halo, with a gentle tinted light falling onto the dome. The mark keeps its own colours.
  buildGlyph() {
    const { haloTex } = sharedTextures();
    const { k } = this.dims;
    const tint = new THREE.Color(this.harnessHex());
    this.glow.color.copy(tint);
    this.glowMode = 'crown';
    const ctl = [];
    // The glyph hangs off the pivot, not the squash group: squash / stretch would scale a sprite
    // non-uniformly (a wide or skinny, skewed mark). syncGlyph() keeps it riding the squashed head top.
    this.glyphG = new THREE.Group(); this.pivot.add(this.glyphG); this.glyphG.position.y = Y0;
    this.badgeSize = 0.25 * Math.max(0.95, k);
    this.badgeGap = 0.075;
    // no depth test: the halo dips just below the head top, and a depth-tested sprite gets sliced by the
    // dome / hat at high orbits. renderOrder keeps halo under mark, both over the bot.
    this.haloMat = this.own(new THREE.SpriteMaterial({ map: haloTex, color: tint.clone(), transparent: true, depthWrite: false, depthTest: false, opacity: 0.5, toneMapped: false }));
    this.iconMat = this.own(new THREE.SpriteMaterial({ map: iconTexture(this.harness, this.theme), transparent: true, depthWrite: false, depthTest: false, toneMapped: false }));
    const halo = new THREE.Sprite(this.haloMat); halo.renderOrder = 8;
    const icon = new THREE.Sprite(this.iconMat); icon.renderOrder = 9;
    const light = new THREE.PointLight(tint.clone(), 0, 0.95, 1.6);
    this.glyphG.add(halo, icon, light);
    this.crownSprite = [halo, icon, light];
    this.crownIcon = icon; this.crownHalo = halo; this.crownLight = light;
    this.setBadgeScale(1);
    ctl.push((g, col) => {
      const a = this.theme === 'light' ? 0.34 : 0.5;
      this.haloMat.color.copy(col);
      this.haloMat.opacity = a * Math.min(1.35, 0.55 + 0.6 * g);
      light.color.copy(col).lerp(WHITE, 0.45); light.intensity = 0.003 + 0.01 * Math.min(1.2, g);
      this.iconMat.opacity = 0.9 + 0.1 * Math.min(1, g);
    });
    this.glow.ctl = ctl;
    this.setGlow(this.opts.state === 'idle' ? 0.22 : 0.92, tint);
  }

  // Badge scale > 1 enlarges the floating mark for tiny avatars (24/40px) without moving it into the hat.
  setBadgeScale(scale = 1) {
    if (!this.crownIcon) return;
    const S = this.badgeSize * scale;
    const base = this.headTop + this.badgeGap * Math.sqrt(scale) + S / 2;
    this.crownBase = base;
    this.crownIcon.scale.setScalar(S); this.crownIcon.position.y = base;
    this.crownHalo.scale.setScalar(S * (2.15 - 0.25 * Math.min(1.2, scale - 1))); this.crownHalo.position.set(0, base, 0); // concentric with the mark at every orbit
    this.crownLight.position.set(0, base - 0.02, 0.06);
    this.glyphTop = base + S / 2 + 0.014; // + idle bob
    this.badge = scale;
  }

  // Squash / stretch moves the head top; the glyph follows it with a constant gap at uniform scale.
  syncGlyph(sc = 1, sy = 1) {
    if (!this.glyphG) return;
    const top = Y0 + this.headTop;
    this.glyphG.position.y = top * sc * sy - this.headTop * sc;
    this.glyphG.scale.setScalar(sc);
  }

  // Theme swap: monochrome marks (Codex, OpenCode) flip light-on-dark / dark-on-light; halos retint.
  setTheme(theme) {
    this.theme = theme === 'light' ? 'light' : 'dark';
    if (this.ringMat) this.ringMat.color.set(RING_INK[this.theme]);
    if (!this.iconMat) return;
    this.iconMat.map = iconTexture(this.harness, this.theme); this.iconMat.needsUpdate = true;
    this.glow.color.set(this.harnessHex());
    this.rebuildHead();
  }

  // Headwear colours are guarded against the stage, so a theme swap rebuilds the hat (same geometry,
  // so the measured top and the floating mark stay put).
  rebuildHead() {
    if (!this.headG || this.config.head === 'none') return;
    const top = this.headTop;
    _activeLook = this.look;
    this.body.remove(this.headG);
    this.headG.traverse((o) => { if (o.geometry) o.geometry.dispose(); });
    for (const x of this.headOwn || []) x.dispose && x.dispose();
    const d0 = this.disposables.length;
    this.buildHead(this.config.head);
    this.headOwn = this.disposables.splice(d0);
    this.headTop = top;
  }

  setGlow(g, col) {
    const k = Math.max(0, g);
    for (const f of this.glow.ctl) f(k, col);
    if (this.floorGlow) {
      const m = this.floorGlow.material;
      m.color.copy(col);
      m.opacity = this.floorGlowK * Math.min(1.5, k) * this.floorLift;
    }
  }

  // ----- ground: tight contact occlusion, wide penumbra, faint coloured floor bounce -----
  buildFx() {
    const { radialTex, shadowTex, contactTex, sparkTex } = sharedTextures();
    const { k } = this.dims;
    const flat = (w, d, mat, y) => { const m = new THREE.Mesh(new THREE.PlaneGeometry(w, d), mat); m.rotation.x = -Math.PI / 2; m.position.y = y; m.renderOrder = -1; return m; };
    this.shadowMat = this.own(new THREE.MeshBasicMaterial({ map: shadowTex, color: '#000', transparent: true, depthWrite: false, opacity: 0.5 }));
    this.contactMat = this.own(new THREE.MeshBasicMaterial({ map: contactTex, color: '#000', transparent: true, depthWrite: false, opacity: 0.6 }));
    this.feetShadowMat = this.own(new THREE.MeshBasicMaterial({ map: contactTex, color: '#000', transparent: true, depthWrite: false, opacity: 0.7 }));
    const wide = flat(1.3 * k, 0.95 * k, this.shadowMat, 0.0015); wide.position.z = 0.03;
    const contact = flat(0.6 * k, 0.4 * k, this.contactMat, 0.002); contact.position.z = 0.03;
    const feet = [-1, 1].map((side) => { const f = flat(0.24 * k, 0.26 * k, this.feetShadowMat, 0.0025); f.position.set(side * 0.152 * k, 0.0025, 0.035); return f; });
    this.ground = new THREE.Group(); this.ground.add(wide, contact, ...feet);
    this.shadowBase = 0.48;
    this.floorGlowK = 0.06;
    this.floorLift = 1;
    const fg = this.own(new THREE.MeshBasicMaterial({ map: radialTex, color: this.harnessHex(), transparent: true, depthWrite: false, opacity: 0, toneMapped: false }));
    this.floorGlow = flat(0.95 * k, 0.75 * k, fg, 0.003); this.floorGlow.position.z = 0.05;
    this.ground.add(this.floorGlow);
    this.ringMat = this.own(new THREE.MeshBasicMaterial({ color: RING_INK[this.theme], transparent: true, opacity: 0, depthWrite: false, toneMapped: false }));
    this.ring = new THREE.Mesh(new THREE.TorusGeometry(0.42, 0.011, 8, 96), this.ringMat); this.ring.rotation.x = Math.PI / 2; this.ring.position.y = 0.01; this.ring.visible = false;
    this.sparks = [];
    const cols = ['#FFE7A3', '#FFFFFF', this.harnessHex(), '#FFD06B'];
    for (let i = 0; i < 14; i++) {
      const m = this.own(new THREE.SpriteMaterial({ map: sparkTex, color: cols[i % cols.length], transparent: true, depthWrite: false, toneMapped: false, opacity: 0 }));
      const sp = new THREE.Sprite(m); sp.visible = false;
      const a = (i / 14) * TAU + (i % 3) * 0.3;
      sp.userData.v = new THREE.Vector3(Math.cos(a) * (0.55 + (i % 4) * 0.12), 0.9 + (i % 5) * 0.16, Math.sin(a) * 0.35);
      this.sparks.push(sp); this.holder.add(sp);
    }
    this.holder.add(this.ground, this.ring);
    this.updateGround(0);
  }

  updateGround(lift) {
    const b = this.shadowBase;
    const l = Math.max(0, lift);
    const near = 1 - Math.min(1, l * 7);
    this.contactMat.opacity = b * 1.05 * near;
    this.feetShadowMat.opacity = b * 0.95 * near;
    this.shadowMat.opacity = b * 0.62 * (1 - Math.min(0.65, l * 1.6));
    const spread = 1 + Math.min(0.5, l * 1.2);
    this.ground.children[0].scale.set(spread, spread, 1);
    this.floorLift = 1 - Math.min(0.85, l * 2.5);
  }

  // ----- expression -----
  setExpression(id) { this.expr = id; }

  applyFace(f) {
    for (const e of this.eyes) {
      const kind = e.side < 0 ? f.eyeL : f.eyeR;
      const sc = e.side < 0 ? f.sL : f.sR;
      const closed = f.blink;
      e.sq.visible = kind === 'bean' && closed < 0.98;
      e.up.visible = kind === 'up';
      e.down.visible = kind === 'down' || (kind === 'bean' && closed >= 0.98);
      e.sq.scale.set(sc, sc * f.squash * (1 - closed * 0.98), 1);
      e.sq.position.y = f.squash < 1 ? -(1 - f.squash) * 0.026 : 0;
      e.cl.forEach((cl, i) => { cl.visible = f.wake > 0.05; cl.scale.setScalar(this.catch[i].r * f.wake); });
      const b = e.side < 0 ? f.browL : f.browR;
      e.browG.visible = !!b;
      if (b) { e.brow.position.y = 0.088 + b.dy; e.brow.rotation.z = Math.PI / 2 + b.rot * e.side * -1; }
    }
    for (const k in this.mouths) this.mouths[k].visible = k === f.mouth;
    if (f.lookX !== this.eyeLook.x || f.lookY !== this.eyeLook.y) { this.eyeLook.x = f.lookX; this.eyeLook.y = f.lookY; this.placeEyes(f.lookX, f.lookY); }
  }
}

export { Y0, CREAM, IVORY };
