// The capsule, ray traced. A capsule is one of the few shapes whose surfaces a fragment shader can solve exactly, so
// this is no mesh and no baked texture: every pixel follows its own ray through a turned metal cap, a thick glass
// body, and is lit by the same small studio (one key softbox, two strips, two dark flags).
// Nothing here animates by itself: the engine (engine.ts) says where everything is, and a stage at rest draws nothing.

export const MAX_CAPS = 9;

export const VERT = `#version 300 es
in vec2 p;
void main(){ gl_Position = vec4(p, 0., 1.); }`;

export const FRAG = `#version 300 es
precision highp float;
precision highp int;
out vec4 frag;

#define CAPS ${MAX_CAPS}

uniform vec2 uRes;        // the stage, device pixels
uniform vec2 uOrg;        // its corner in the drawing buffer
uniform int uSpp;
uniform vec3 uEye;
uniform mat3 uCam;        // right, up, back
uniform float uFocal;     // of half the stage's height
uniform int uN;
uniform vec3 uPos[CAPS];
uniform mat3 uRot[CAPS];      // world to the body's own space (its long way is y)
uniform vec3 uCapOff[CAPS];   // the cap's place in the body's space
uniform mat3 uCapRot[CAPS];   // body space to the cap's
uniform float uScale[CAPS];
uniform float uFade[CAPS];
uniform vec4 uCapCol[CAPS];   // rgb, metal
uniform vec4 uCapMat[CAPS];   // roughness, flutes (count), flute depth, lathe
uniform vec4 uBodyCol[CAPS];  // rgb, glass (1) or solid (0)
uniform vec4 uBodyMat[CAPS];  // roughness, metal, imprint (0/1), imprint row
uniform vec3 uInk[CAPS];      // the imprint's colour
uniform sampler2D uPrint;
uniform float uPrintRows;
uniform vec3 uGround;     // the surface the page draws it on (linear)
uniform float uDark;      // 0 on a light surface, 1 on a dark one, 2 on a dark one as a small picture (gLit)
uniform float uFloor;     // the floor its shadow falls on
uniform float uShade;     // how strong that shadow is
uniform float uSweep;     // a band of light crossing it, -1..1 (off outside)

const float RC = .5;      // the cap's radius, outside
const float RCI = .4665;   // inside
const float RB = .466;    // the body's radius, outside
const float RBI = .408;   // inside
const float CY = .75;           // the dome's centre from the middle
const float BTOP = .46;         // the body's open end
const float CBOT = -.02;        // the cap's open end
const float IOR = 1.47;
const float FAR = 1e8;
float gLit = 0.;          // metal on a dark page mirrors the lit room, not the page (uDark 2: a small picture)
float gJ = 0.;            // this sample's own shift, so a spread highlight has no steps

float sq(float x){ return x*x; }

// ---- the studio -----------------------------------------------------------------------------------------------------
float card(vec3 d, vec3 c, vec3 u, vec2 h, float soft){
  float z = dot(d, c);
  if (z <= 0.02) return 0.;
  vec3 v = cross(c, u);
  vec2 q = vec2(dot(d, u), dot(d, v)) / z;
  vec2 e = smoothstep(h + soft, h - soft, abs(q));
  float k = (h.x * h.y) / ((h.x + soft * .55) * (h.y + soft * .55));
  return e.x * e.y * k;
}

// What a ray that leaves the object sees. Straight on it is the page's own surface, so the glass is truly clear on it.
vec3 room(vec3 d, float rough, float thru){
  float s = .015 + rough * 1.05;
  vec3 key  = normalize(vec3(-.52, .74, .46));
  vec3 kr   = normalize(cross(vec3(0,1,0), key));
  vec3 str  = normalize(vec3(.93, .16, .34));
  vec3 sr   = normalize(cross(vec3(0,1,0), str));
  vec3 rim  = normalize(vec3(-.86, .10, -.50));
  vec3 rr   = normalize(cross(vec3(0,1,0), rim));
  vec3 rim2 = normalize(vec3(.70, .34, -.62));
  vec3 r2   = normalize(cross(vec3(0,1,0), rim2));
  float K = card(d, key, kr, vec2(.62, .46), s);
  // The key is a window of two panes: the thin bar between them is what makes a highlight read as a real light.
  K *= 1. - .85 * (1. - smoothstep(.02, .05, rough)) * (1. - smoothstep(.012, .026, abs(dot(d, kr) / max(dot(d, key), .05))));
  float S = card(d, str, sr, vec2(.13, 1.1), s);
  float R = card(d, rim, rr, vec2(.20, 1.3), s);
  float R2 = card(d, rim2, r2, vec2(.12, 1.0), s);
  float up = smoothstep(-.9, 1., d.y);
  if (uDark > .5 && gLit < .5) {
    vec3 base = mix(uGround * .55, uGround * 1.6 + .012, up);
    float back = smoothstep(.15, -.75, d.z);
    base = mix(base, mix(uGround * 1.5 + .018, uGround, thru), back);
    vec3 c = base;
    c += vec3(1., .975, .94) * K * 3.1;
    c += vec3(.90, .95, 1.) * S * 1.9;
    c += vec3(1., .98, .95) * R * 1.7;
    c += vec3(.92, .96, 1.) * R2 * 1.1;
    return c;
  }
  // The room in front of it is a graded grey, darkest at the horizon: metal on a pale page is drawn by what it mirrors.
  float hor = exp(-sq((d.y + .06) / (.26 + rough)));
  vec3 base = mix(vec3(.46, .46, .45), vec3(.80, .80, .79), up) * (1. - .52 * hor);
  float back = smoothstep(.05, -.62, d.z);
  base = mix(base, mix(vec3(.20), uGround, thru), back);
  // Two dark flags beside a bright set: they draw the edges of glass and metal on a pale page.
  float flag = card(d, normalize(vec3(-.97, .0, -.12)), vec3(0,1,0), vec2(1.4, .24), s + .04) + card(d, normalize(vec3(.93, .0, -.34)), vec3(0,1,0), vec2(1.4, .26), s + .04);
  base *= 1. - (gLit > .5 ? .30 : .86) * min(flag, 1.);
  float low = card(d, normalize(vec3(.1, -.93, .35)), vec3(1,0,0), vec2(1.1, .5), s + .15);
  base *= 1. - .45 * low;
  vec3 c = base;
  c += vec3(1., .985, .96) * K * 2.6;
  c += vec3(.97, .985, 1.) * S * 1.7;
  return c;
}

vec3 env(vec3 d, float rough){ return room(d, rough, 0.); }

// Light falling on a matt surface that faces n.
vec3 irr(vec3 n){
  float k = sq(max(dot(n, normalize(vec3(-.52, .74, .46))) * .5 + .5, 0.));
  float s = sq(max(dot(n, normalize(vec3(.93, .16, .34))) * .5 + .5, 0.));
  float r = sq(max(dot(n, normalize(vec3(-.86, .10, -.50))) * .5 + .5, 0.));
  float up = n.y * .5 + .5;
  if (uDark > .5) return vec3(1., .98, .95) * k * 1.02 + vec3(.9, .95, 1.) * s * .20 + r * .12 + mix(uDark > 1.5 ? vec3(.10) : uGround * .5, vec3(uDark > 1.5 ? .22 : .10), up);
  return vec3(1., .99, .97) * k * .84 + s * .17 + r * .06 + mix(uGround * .22, vec3(.30), up);
}

// ---- one half of the shell: a tube with a round end at -c, open at top ------------------------------------------------
float half_(vec3 o, vec3 d, float r, float c, float top, float tmin){
  float best = FAR;
  float a = dot(d.xz, d.xz), b = dot(o.xz, d.xz), h = b*b - a*(dot(o.xz, o.xz) - r*r);
  if (h > 0. && a > 1e-7) {
    h = sqrt(h);
    float t = (-b - h) / a, y = o.y + t*d.y;
    if (t > tmin && y > -c && y < top) best = t;
    else { t = (-b + h) / a; y = o.y + t*d.y; if (t > tmin && y > -c && y < top) best = t; }
  }
  vec3 q = o + vec3(0., c, 0.);
  b = dot(q, d); h = b*b - dot(q, q) + r*r;
  if (h > 0.) {
    h = sqrt(h);
    float t = -b - h;
    if (t > tmin && t < best && q.y + t*d.y <= 0.) best = t;
    t = -b + h;
    if (t > tmin && t < best && q.y + t*d.y <= 0.) best = t;
  }
  return best;
}
vec3 halfN(vec3 p, float r, float c){ return p.y > -c ? vec3(p.x, 0., p.z) / r : (p + vec3(0., c, 0.)) / r; }
float ring(vec3 o, vec3 d, float y, float r0, float r1, float tmin){
  if (abs(d.y) < 1e-6) return FAR;
  float t = (y - o.y) / d.y;
  if (t < tmin) return FAR;
  float q = length(o.xz + t*d.xz);
  return q > r0 && q < r1 ? t : FAR;
}

// ---- surfaces ---------------------------------------------------------------------------------------------------------
vec3 F0(vec3 f, float c){ return f + (1. - f) * pow(1. - clamp(c, 0., 1.), 5.); }

// Metal turned on a lathe: its fine rings spread a highlight along the piece, a fan on the dome.
vec3 metal(vec3 n, vec3 v, vec3 col, float rough, vec3 along, float lathe){
  vec3 c = vec3(0.);
  float w = 0.;
  gLit = uDark > 1.5 ? 1. : 0.;
  if (lathe > .01) {
    for (int i = -2; i <= 2; i++) {
      float x = (float(i) + gJ) * .5;
      vec3 m = normalize(n + along * x * lathe);
      float g = exp(-x*x*1.6);
      c += env(reflect(-v, m), rough) * g; w += g;
    }
    c /= w;
  } else c = env(reflect(-v, n), rough);
  gLit = 0.;
  return c * F0(col, max(dot(n, v), 0.));
}

vec3 sweepLight(vec3 pw, vec3 n, vec3 v){
  if (uSweep < -1.5 || uSweep > 1.5) return vec3(0.);
  float a = pw.x * .55 + pw.y * .8;
  float b = exp(-sq((a - uSweep * 1.7) / .16));
  return vec3(1., .985, .95) * b * (.16 + .84 * pow(1. - max(dot(n, v), 0.), 2.)) * (uDark > .5 ? .75 : .9);
}

// The cap, from outside or from inside. p, n and v in the cap's own space, its dome up.
vec3 shadeCap(int k, vec3 p, vec3 n, vec3 v, bool inside, mat3 toW, vec3 pw){
  vec4 C = uCapCol[k], M = uCapMat[k];
  float rough = M.x;
  vec3 along = vec3(0., 1., 0.);
  float ao = 1.;
  if (!inside) {
    float dome = p.y - CY;
    if (dome < 0.) {
      // Flutes run the barrel's length between two turned lands.
      if (M.y > .5) {
        float land = smoothstep(CBOT + .085, CBOT + .105, p.y) * smoothstep(CY - .035, CY - .055, p.y);
        float th = atan(p.z, p.x);
        float f = th * M.y;
        float graze = smoothstep(.02, .42, abs(dot(n, v)));
        float s = sin(f);
        float prof = s * (1. - .35 * s * s);
        vec3 tn = vec3(-n.z, 0., n.x);
        n = normalize(n + tn * prof * M.z * land * graze);
        ao *= mix(1., .80 + .20 * cos(f), land * graze);
      }
      float g1 = p.y - (CBOT + .055), g2 = p.y - (CY - .018);
      float w = .011;
      n = normalize(n + along * .75 * (clamp(g1 / w, -1., 1.) * exp(-sq(g1 / w)) + clamp(g2 / w, -1., 1.) * exp(-sq(g2 / w))));
      ao *= 1. - .35 * exp(-sq(g1 / w)) - .35 * exp(-sq(g2 / w));
    } else along = normalize(vec3(0., 1., 0.) - n * n.y + 1e-4);
  } else { ao = .34; rough = .34; }
  vec3 nw = toW * n, vw = toW * v, aw = toW * along;
  vec3 c;
  if (C.a > .5) c = metal(nw, vw, C.rgb, rough, aw, inside ? .5 : M.w) * ao;
  else {
    float f = F0(vec3(.045), max(dot(nw, vw), 0.)).x;
    c = C.rgb * irr(nw) * ao * (1. - f) + env(reflect(-vw, nw), rough) * f * mix(.5, 1., ao);
  }
  return c + (inside ? vec3(0.) : sweepLight(pw, nw, vw));
}

// The name along the body, as a real capsule is printed: read up its length, on the side it shows.
float print_(int k, vec3 p){
  if (uBodyMat[k].z < .001) return 0.;
  float y = p.y;
  float th = atan(p.x, p.z);
  // The panel: from just under the cap to where the dome turns in, its own height round the barrel.
  float u = (y + CY + .06) / (CY + .06 + CBOT - .07);
  float v = .5 + th / .4829;
  if (u < 0. || u > 1. || v < 0. || v > 1.) return 0.;
  float row = uBodyMat[k].w;
  return texture(uPrint, vec2(u, (row + v) / uPrintRows)).r * uBodyMat[k].z;
}

vec3 shadeBody(int k, vec3 p, vec3 n, vec3 v, float capEdge, mat3 toW, vec3 pw){
  vec4 C = uBodyCol[k], M = uBodyMat[k];
  float ink = print_(k, p);
  vec3 col = mix(C.rgb, uInk[k], ink);
  // Under the cap's edge the light falls away.
  float ao = 1. - .62 * exp(-max(capEdge - p.y, 0.) * 13.);
  vec3 nw = toW * n, vw = toW * v;
  vec3 c;
  if (M.y > .5) {
    vec3 along = p.y > -CY ? vec3(0., 1., 0.) : normalize(vec3(0., 1., 0.) - n * n.y + 1e-4);
    c = metal(nw, vw, mix(C.rgb, C.rgb * .12, ink), M.x, toW * along, .42) * ao;
  } else {
    float f = F0(vec3(.045), max(dot(nw, vw), 0.)).x;
    c = col * irr(nw) * ao * (1. - f) + env(reflect(-vw, nw), M.x) * f * mix(.45, 1., ao);
  }
  return c + sweepLight(pw, nw, vw);
}

// A round-ended rod: the sleeve a ray must meet to be followed.
float rod(vec3 o, vec3 d, vec3 a, vec3 b, float r){
  vec3 ba = b - a, oa = o - a;
  float bb = dot(ba, ba), bd = dot(ba, d), bo = dot(ba, oa), od = dot(d, oa), oo = dot(oa, oa);
  float A = bb - bd*bd, B = bb*od - bo*bd, C = bb*oo - bo*bo - r*r*bb, h = B*B - A*C;
  if (h < 0.) return FAR;
  float t = (-B - sqrt(h)) / A, y = bo + t*bd;
  if (y > 0. && y < bb) return t;
  vec3 oc = y <= 0. ? oa : o - b;
  B = dot(d, oc); C = dot(oc, oc) - r*r; h = B*B - C;
  return h > 0. ? -B - sqrt(h) : FAR;
}

// ---- one capsule ------------------------------------------------------------------------------------------------------
// o, d in the body's space (d unit). Its colour, or alpha 0 for a miss.
bool capsule(int k, vec3 o, vec3 d, mat3 toW, out vec3 col, out float dist){
  vec3 co = uCapRot[k] * (o - uCapOff[k]), cd = uCapRot[k] * d;
  bool glass = uBodyCol[k].a > .5;
  vec3 T = vec3(1.);
  col = vec3(0.);
  dist = FAR;
  bool inGlass = false;
  float eps = 1e-4;
  bool any = false;
  float gone = 0.;
  mat3 capToW = toW * transpose(uCapRot[k]);
  for (int i = 0; i < 10; i++) {
    // the cap: its dome is up, so its half is this one upside down
    vec3 mo = vec3(co.x, -co.y, co.z), md = vec3(cd.x, -cd.y, cd.z);
    float tc = half_(mo, md, RC, CY, -CBOT, eps);
    float tci = half_(mo, md, RCI, CY, -CBOT, eps);
    float tcr = ring(co, cd, CBOT, RCI, RC, eps);
    float tb = half_(o, d, RB, CY + RC - RB, BTOP, eps);
    float tbi = glass ? half_(o, d, RBI, CY + RC - RB, BTOP, eps) : FAR;
    float tbr = ring(o, d, BTOP, glass ? RBI : 0., RB, eps);
    float t = min(min(min(tc, tci), tcr), min(min(tb, tbi), tbr));
    if (t > FAR * .5) {
      if (!any) return false;
      col += T * room(toW * d, .02, 1.);
      return true;
    }
    any = true;
    if (i == 0) dist = t;
    vec3 p = o + d*t, cp = co + cd*t;
    if (inGlass) T *= exp(-(1.02 - uBodyCol[k].rgb) * t * 5.2);
    vec3 pw = toW * p + uPos[k] / max(uScale[k], 1e-3);
    if (t == tc || t == tci) {
      bool ins = t == tci;
      vec3 mp = vec3(cp.x, -cp.y, cp.z);
      vec3 n = halfN(mp, ins ? RCI : RC, CY); n.y = -n.y;
      if (dot(n, cd) > 0.) { n = -n; ins = true; }
      col += T * shadeCap(k, cp, n, -cd, ins, capToW, pw);
      return true;
    }
    if (t == tcr) {
      float w = (length(cp.xz) - RCI) / (RC - RCI) * 2. - 1.;
      vec3 n = normalize(vec3(cp.x, 0., cp.z) / length(cp.xz) * w * .35 + vec3(0., -1., 0.));
      vec3 nw = capToW * n;
      col += T * (uCapCol[k].a > .5 ? metal(nw, -(toW*d), uCapCol[k].rgb, .42, nw, 0.) : uCapCol[k].rgb * irr(nw)) * .7;
      return true;
    }
    if (!glass) {
      if (t == tbr) { col += T * uBodyCol[k].rgb * .25 * irr(toW * vec3(0,1,0)); return true; }
      vec3 n = halfN(p, RB, CY + RC - RB);
      float edge = uCapOff[k].y + CBOT;
      col += T * shadeBody(k, p, n, -d, edge, toW, pw);
      return true;
    }
    // Glass: some of it reflects the room, the rest goes on through, bent.
    vec3 n; bool into;
    if (t == tbr) {
      // the ground edge of the glass: it holds the light rather than bending it, one clean bright line
      vec3 nr = toW * vec3(0., 1., 0.);
      float w = abs((length(p.xz) - RBI) / (RB - RBI) * 2. - 1.);
      vec3 l = env(reflect(toW * d, normalize(nr + toW * vec3(p.x, 0., p.z) * .4)), .34);
      col += T * (l * .30 + irr(nr) * .20) * (1. - .35 * w * w);
      T *= .52;
      inGlass = !inGlass && d.y < 0. ? true : false;
      o = p + d * 3e-4;
      co = uCapRot[k] * (o - uCapOff[k]);
      continue;
    }
    if (t == tb) n = halfN(p, RB, CY + RC - RB);
    else n = -halfN(p, RBI, CY + RC - RB);
    into = dot(n, d) < 0.;
    if (!into) n = -n;
    float eta = into ? 1. / IOR : IOR;
    float ct = max(-dot(d, n), 0.);
    float f0 = sq((IOR - 1.) / (IOR + 1.));
    float ctt = ct;
    vec3 rf = refract(d, n, eta);
    bool tir = dot(rf, rf) < .5;
    if (!into && !tir) ctt = max(-dot(rf, n), 0.);
    float F = tir ? 1. : f0 + (1. - f0) * pow(1. - ctt, 5.);
    if (t == tb && i == 0) {
      vec3 nw = toW * n;
      float edge = uCapOff[k].y + CBOT;
      float ao = 1. - .55 * exp(-max(edge - p.y, 0.) * 15.);
      col += T * F * env(reflect(toW * d, nw), .01) * ao;
      col += sweepLight(pw, nw, -(toW * d)) * .7;
      float ink = print_(k, p);
      if (ink > 0.) {
        col += T * ink * uInk[k] * irr(nw) * .96;
        T *= 1. - ink * .97;
      }
      T *= mix(1., .55, exp(-max(edge - p.y, 0.) * 15.));
    } else if (!tir) col += T * F * env(reflect(toW * d, toW * n), .03) * (uDark > .5 ? .55 : .28);
    if (tir) { d = reflect(d, n); }
    else { T *= 1. - F; d = rf; inGlass = into; }
    d = normalize(d);
    o = p + d * 3e-4;
    co = uCapRot[k] * (o - uCapOff[k]); cd = uCapRot[k] * d;
    gone += t;
    if (max(T.r, max(T.g, T.b)) < .012) return true;
  }
  col += T * uGround;
  return true;
}

// The shadow under it: soft, and softer the higher it floats.
float shadowAt(vec3 g, int k){
  mat3 inv = transpose(uRot[k]);
  float s = uScale[k];
  vec3 a = uPos[k] + inv * vec3(0., -CY, 0.) * s, b = uPos[k] + inv * (vec3(0., CY, 0.) + uCapOff[k]) * s;
  vec3 pa = g - a, ba = b - a;
  float h = clamp(dot(pa.xz, ba.xz) / max(dot(ba.xz, ba.xz), 1e-4), 0., 1.);
  vec3 q = a + ba * h;
  float lift = max(min(a.y, b.y) - RC * s - g.y, 0.);
  float sig = (.40 + lift * .55) * s;
  float dd = length((g - q).xz);
  return exp(-sq(dd / sig)) / (1. + lift * 1.3) * uFade[k];
}

vec4 pixel(vec2 fc){
  vec2 q = (fc - .5 * uRes) / (.5 * uRes.y);
  vec3 rd = normalize(uCam * vec3(q, -uFocal));
  vec3 best = vec3(0.); float bt = FAR, ba = 0.;
  for (int k = 0; k < uN; k++) {
    if (uFade[k] < .004) continue;
    float s = uScale[k];
    vec3 o = uEye - uPos[k];
    // a sphere round it and its lifted cap first
    vec3 c = transpose(uRot[k]) * (uCapOff[k] * .5) * s;
    float br = (CY + .52 + length(uCapOff[k]) * .5) * s;
    vec3 oc = o - c;
    float b = dot(oc, rd), h = b*b - dot(oc, oc) + br*br;
    // they come nearest first (engine.ts): one that is all behind what is there already is not followed
    if (h < 0. || -b - sqrt(h) > bt) continue;
    vec3 lo = uRot[k] * o / s, ld = uRot[k] * rd;
    // then a close round sleeve: only rays that meet it are followed
    vec2 off = uCapOff[k].xz;
    float pad = RC + .03 + length(off) + (uCapOff[k].y > .02 ? .2 : 0.);
    if (rod(lo, ld, vec3(0., -CY, 0.), vec3(0., CY + max(uCapOff[k].y, 0.), 0.), pad) > FAR * .5) continue;
    float skip = max((-b - sqrt(h)) / s - .02, 0.);
    vec3 col; float t;
    if (capsule(k, lo + ld * skip, ld, transpose(uRot[k]), col, t)) {
      t = (t + skip) * s;
      if (t < bt) { bt = t; best = col; ba = uFade[k]; }
    }
  }
  vec4 outc = vec4(best * ba, ba);
  if (ba < .999 && uShade > 0. && rd.y < -1e-4) {
    float t = (uFloor - uEye.y) / rd.y;
    vec3 g = uEye + rd * t;
    float a = 0.;
    for (int k = 0; k < uN; k++) a = 1. - (1. - a) * (1. - clamp(shadowAt(g, k) * uShade, 0., 1.));
    outc.a += (1. - ba) * a;
  }
  return outc;
}

vec3 tone(vec3 c){ vec3 h = .8 + .2 * (1. - exp(-(c - .8) / .2)); return mix(c, h, step(.8, c)); }
vec3 srgb(vec3 c){ return mix(12.92 * c, 1.055 * pow(max(c, 1e-6), vec3(1. / 2.4)) - .055, step(.0031308, c)); }

void main(){
  vec2 fc = gl_FragCoord.xy - uOrg;
  vec4 acc = vec4(0.);
  for (int i = 0; i < uSpp; i++) {
    // An even spread of points in the pixel (the R2 sequence), the first in its middle.
    vec2 j = i == 0 && uSpp == 1 ? vec2(.5) : fract(vec2(.5) + float(i) * vec2(.7548776662, .5698402910));
    gJ = fract(float(i) * .618034 + .5) - .5;
    vec4 c = pixel(fc - .5 + j);
    acc += vec4(tone(c.rgb), c.a);
  }
  acc /= float(uSpp);
  vec3 rgb = acc.a > 0. ? srgb(clamp(acc.rgb / acc.a, 0., 1.)) * acc.a : vec3(0.);
  // a grain under one step of 8 bits, so a soft shadow never bands
  float n = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - .5;
  frag = vec4(rgb + n * acc.a / 255., acc.a + (acc.a > 0. && acc.a < 1. ? n / 255. : 0.));
}`;
