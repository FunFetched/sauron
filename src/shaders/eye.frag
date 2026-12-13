#version 300 es
// The Eye, wreathed in flame. Everything is procedural.
//
// Anatomy, from the middle out: a black slit with a ragged glowing lip; a dark
// iris of radial fibres and cracked crust; a ring of hot flame; a billowing
// body of fire; and jets streaming out sideways from both corners.
//
// Coordinates: p is in "eye units", the screen height is 1 at uScale == 1,
// y points up, (0, 0) is the centre of the fire.
precision highp float;
precision highp int;

uniform vec2 uRes;     // backing-store size in pixels
uniform float uTime;   // seconds
uniform vec3 uPupil;   // xy: centre of the slit in eye units, z: slit width multiplier
uniform float uFlare;  // 0 = resting, ~1.6 = full fury
uniform float uScale;  // shrinks the eye to fit narrow screens

out vec4 fragColor;

const float BODY_H = 0.42;      // half-height of the fire at its centre
const float TAIL_A = 0.46;      // half-width of the body before it thins into the jets
const float TAIL_FLOOR = 0.09;  // thickness of the far jets relative to the body
const vec2 IRIS = vec2(0.23, 0.24);
const float PUPIL_W = 0.055;
const float PUPIL_H = 0.21;
const float GAZE_X = 0.15;      // must match GAZE_REACH.x in src/lib.rs
const float IRIS_FLOW = 1.3;    // outflow across the iris, in log-radius per second
const float LIP_FLOW = 2.4;     // how hard flamelets are flung off the lip of the slit

// ---------------------------------------------------------------- noise ----
// Integer hashing stays stable however large the coordinates grow.
uint pcg(uint v) {
    uint s = v * 747796405u + 2891336453u;
    uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

uint hash3(ivec3 p) {
    return pcg(uint(p.x) * 1597334677u ^ uint(p.y) * 3812015801u ^ uint(p.z) * 2798796415u);
}

vec3 grad(ivec3 p) {
    uint h = hash3(p);
    return vec3(float(h & 1023u), float((h >> 10u) & 1023u), float((h >> 20u) & 1023u))
        * (2.0 / 1023.0) - 1.0;
}

// Gradient noise, roughly in [-0.7, 0.7].
float noise(vec3 p) {
    ivec3 i = ivec3(floor(p));
    vec3 f = fract(p);
    vec3 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    float a = dot(grad(i), f);
    float b = dot(grad(i + ivec3(1, 0, 0)), f - vec3(1, 0, 0));
    float c = dot(grad(i + ivec3(0, 1, 0)), f - vec3(0, 1, 0));
    float d = dot(grad(i + ivec3(1, 1, 0)), f - vec3(1, 1, 0));
    float e = dot(grad(i + ivec3(0, 0, 1)), f - vec3(0, 0, 1));
    float g = dot(grad(i + ivec3(1, 0, 1)), f - vec3(1, 0, 1));
    float h = dot(grad(i + ivec3(0, 1, 1)), f - vec3(0, 1, 1));
    float k = dot(grad(i + ivec3(1, 1, 1)), f - vec3(1, 1, 1));
    return mix(mix(mix(a, b, u.x), mix(c, d, u.x), u.y),
               mix(mix(e, g, u.x), mix(h, k, u.x), u.y), u.z);
}

const mat2 ROT = mat2(0.80, -0.60, 0.60, 0.80);

// Smooth fractal noise. Higher octaves also run faster in z, so detail flickers.
float fbm(vec3 p, int octaves) {
    float sum = 0.0;
    float amp = 0.5;
    for (int i = 0; i < 6; i++) {
        if (i >= octaves) break;
        sum += amp * noise(p);
        p.xy = ROT * p.xy;
        p = p * 2.03 + vec3(3.1, -1.7, 0.0);
        amp *= 0.5;
    }
    return sum;
}

// Ridged fractal noise: thin bright creases on dark, like filaments of flame.
// Detail gathers along the ridges. Roughly 0 .. 1, averaging about 0.2.
float ridged(vec3 p, int octaves) {
    float sum = 0.0;
    float amp = 0.42;
    float weight = 1.0;
    for (int i = 0; i < 6; i++) {
        if (i >= octaves) break;
        float n = 1.0 - min(abs(noise(p)) * 4.2, 1.0);
        n *= n * n;
        sum += n * amp * weight;
        weight = clamp(n * 1.5 + 0.45, 0.0, 1.0);
        p.xy = ROT * p.xy;
        p = p * 2.07 + vec3(3.1, -1.7, 0.0);
        amp *= 0.68;
    }
    return sum;
}

// ------------------------------------------------------------- colour -----
// Heat to colour, in display space: rust, orange, amber, cream, white-hot.
vec3 fire(float h) {
    vec3 c = vec3(0.0);
    c = mix(c, vec3(0.20, 0.012, 0.0), smoothstep(0.00, 0.14, h));
    c = mix(c, vec3(0.60, 0.07, 0.0), smoothstep(0.10, 0.32, h));
    c = mix(c, vec3(0.94, 0.26, 0.01), smoothstep(0.26, 0.52, h));
    c = mix(c, vec3(1.00, 0.50, 0.07), smoothstep(0.46, 0.72, h));
    c = mix(c, vec3(1.00, 0.74, 0.26), smoothstep(0.66, 0.92, h));
    c = mix(c, vec3(1.00, 0.91, 0.58), smoothstep(0.86, 1.12, h));
    c = mix(c, vec3(1.00, 0.98, 0.88), smoothstep(1.06, 1.50, h));
    return c;
}

// Vesica (pointed almond) with half-width w and half-height hh, axis-aligned.
// Negative inside.
float almond(vec2 p, float w, float hh) {
    float r = (w * w + hh * hh) / (2.0 * hh);
    float c = r - hh;
    return max(length(p - vec2(0.0, -c)) - r, length(p - vec2(0.0, c)) - r);
}

// ------------------------------------------------------------- embers -----
vec3 embers(vec2 p, float t) {
    vec3 acc = vec3(0.0);
    for (int layer = 0; layer < 3; layer++) {
        float l = float(layer);
        float scale = 7.0 + l * 6.0;
        vec2 uv = p * scale;
        uv.y -= t * (0.8 + l * 0.35);
        uv.x += noise(vec3(uv * 0.3, t * 0.25 + l * 7.0)) * 1.4;
        ivec2 id = ivec2(floor(uv));
        vec2 f = fract(uv) - 0.5;
        uint h = hash3(ivec3(id, layer + 17));
        float pick = float(h & 0xffffu) / 65535.0;
        if (pick < 0.07) {
            float r = pick / 0.07;
            vec2 off = (vec2(float((h >> 16u) & 0xffu), float((h >> 24u) & 0xffu)) / 255.0 - 0.5) * 0.6;
            float d = length(f - off);
            float twinkle = 0.5 + 0.5 * sin(t * (3.0 + r * 9.0) + r * 40.0);
            float b = smoothstep(0.10, 0.0, d) * twinkle * (1.3 - l * 0.3);
            acc += vec3(1.0, 0.40 + 0.35 * r, 0.08) * b;
        }
    }
    return acc;
}

// --------------------------------------------------------------- main -----
void main() {
    float t = uTime;
    float flare = uFlare;
    vec2 pc = uPupil.xy;

    vec2 p = (gl_FragCoord.xy - 0.5 * uRes) / uRes.y;
    p /= uScale * (1.0 + 0.012 * sin(t * 0.37));  // slow breathing
    p -= pc * 0.30;                                 // the whole fire leans into its gaze

    // Heat haze.
    p += vec2(noise(vec3(p * 7.0, t * 0.9)), noise(vec3(p * 7.0 + 31.7, t * 0.9))) * 0.003;

    // ---- the envelope: a round body drawn out sideways into two jets ----
    float ax = abs(p.x) / TAIL_A;
    float bodyness = 1.0 / (1.0 + ax * ax * ax * sqrt(ax));  // 1 in the body, 0 far down the jets
    float g = mix(TAIL_FLOOR, 1.0, bodyness);
    float lift = mix(0.92, 1.08, smoothstep(-0.2, 0.2, p.y));  // fire rises: taller above
    float uy = p.y / (g * BODY_H * lift * (1.0 + 0.10 * flare));
    float au = abs(uy);                                      // 0 on the axis, 1 at the edge
    float beyond = max(au - 1.0, 0.0) * g * BODY_H;          // rough distance outside the fire

    // ---- polar coordinates about the slit ----
    vec2 q = p - pc;
    q.x /= 1.0 - 0.2 * clamp(abs(pc.x) / GAZE_X, 0.0, 1.0);  // foreshortening as it turns aside
    float r = length(q);
    vec2 dir = q / max(r, 1e-4);   // a direction on the unit circle: seamless, unlike an angle
    float lr = log(r + 0.03);
    float rd = length(q / IRIS);   // 1 at the edge of the iris

    float heat = 0.0;
    float shape = (1.0 - au) * 1.7;

    // ---- the torrent out of the slit ----
    // Gouts of heat race across the iris and on into the fire around it. Every layer near the
    // slit shares this one outflow, measured in log-radius, so it reads as a single torrent
    // that gathers speed as it spreads, not as sheets sliding over each other.
    float flow = t * IRIS_FLOW;
    float carry = smoothstep(2.7, 1.0, rd);  // how much of the torrent survives this far out
    vec2 sway = vec2(0.0);
    float surge = 0.4;
    if (carry > 0.0) {
        sway = vec2(noise(vec3(dir * 2.0, lr * 1.6 - flow * 1.3)), noise(vec3(dir * 2.0 + 5.0, lr * 1.6 - flow * 1.3)));
        surge = smoothstep(-0.12, 0.28, fbm(vec3(dir * 4.0 + sway * 0.5, lr * 3.4 - flow * 3.4), 3));
    }

    // ---- the body of fire ------------------------------------------------
    if (au < 2.0) {
        // A slow billowing that everything shares.
        vec2 billow = vec2(noise(vec3(p * 2.6, t * 0.45)), noise(vec3(p * 2.6 + 17.0, t * 0.45)));
        vec2 curl = vec2(noise(vec3(p * 8.0, t * 0.8 + 40.0)), noise(vec3(p * 8.0 + 23.0, t * 0.8 + 40.0)));
        shape = (1.0 - au - billow.x * 0.22) * 1.7;

        // Along-stream coordinate, stretched out in the jets, running outward on both sides.
        float v = 0.8 * TAIL_A * atan(p.x / TAIL_A) + 0.2 * p.x;
        float va = sqrt(v * v + 0.004);
        float side = p.x * 0.9;
        float w = smoothstep(0.30, 0.62, abs(p.x));  // 0: radial fire, 1: streaming jets

        float fila = 0.0;
        float soft = 0.0;
        if (w < 1.0) {
            // Tongues radiating from the slit.
            vec3 rc = vec3(dir * 9.0 + billow * 1.5 + curl * 0.9, lr * 1.3 - t * 0.72 + billow.x * 0.5 + curl.y * 0.25);
            rc.xy += t * vec2(0.15, -0.095);  // drift through the noise so the tongues boil, not just slide
            float gust = 1.0 + carry * (surge - 0.4) * 0.9;  // the torrent, still felt out here
            fila = ridged(rc, 5) * (1.0 - w) * gust;
            soft = fbm(rc * vec3(0.45, 0.45, 1.4) + 5.0, 4) * (1.0 - w) * gust;
        }
        if (w > 0.0) {
            // Fire streaming along the lens and out through the jets.
            float wave = noise(vec3(va * 3.0 - t * 0.68, side * 2.0, 1.5 + t * 0.13)) * 0.7;
            vec3 sc = vec3(uy * 2.6 + billow.y * 0.5 + wave, va * 2.4 - t * 0.95, side + t * 0.065);
            fila += ridged(sc, 5) * w;
            soft += fbm(sc * 0.5 + 9.0, 4) * w;
        }

        // Long bright arcs sweeping from corner to corner over the eye.
        float wob = noise(vec3(va * 1.6 - t * 0.2, uy * 0.7, side + 4.0));
        float arcN = noise(vec3((uy + wob * 1.3) * 2.6, va * 0.8 - t * 0.34, side + 7.0 + t * 0.1));
        float arc = pow(max(1.0 - abs(arcN) * 3.0, 0.0), 4.0);

        float ring = exp(-pow((rd - 1.3) / 0.45, 2.0));  // the hot ring about the iris
        float f = min(shape, 0.40) * (1.0 - 0.3 * w) + fila * 0.95 + soft * 1.1 + ring * 0.16;
        f += arc * 0.4 * smoothstep(-0.2, 0.5, shape);
        f += w * exp(-uy * uy * 2.5) * 0.10;                   // hot cores of the jets
        f *= 1.0 - 0.9 * smoothstep(0.45, 1.05, abs(p.x));     // jets dim into the distance
        f *= mix(0.86, 1.04, smoothstep(-0.35, 0.25, p.y));     // cooler underneath
        heat = max(f, 0.0) * (1.0 + 0.3 * flare);
    }

    // ---- iris and slit ---------------------------------------------------
    if (rd < 1.45) {
        float dPup = almond(q.yx, PUPIL_H, PUPIL_W * uPupil.z);
        dPup += fbm(vec3(q * vec2(26.0, 10.0), t * 1.3), 2) * 0.02;
        float dp = max(dPup, 0.0);  // distance outside the slit

        // Radial fibres: glowing lashes with dark between them, whipping as they go.
        vec3 ic = vec3(dir * 9.0 + sway * 0.7, lr * 1.6 - flow * 1.6);
        ic.xy += t * vec2(0.09, 0.06);
        float fib = ridged(ic, 4);
        // Cracked crust: dark plates carried out with the flow, fire showing through the seams.
        float plates = fbm(vec3(dir * 4.0, lr * 4.0 - flow * 2.0) + vec3(0.0, 0.0, 3.0), 3);
        float crack = pow(max(1.0 - abs(plates) * 3.2, 0.0), 2.0);
        float iris = 0.05 + fib * (0.5 + 0.6 * surge) + crack * 0.25 + surge * 0.05;  // gouts run along the fibres
        iris *= mix(0.4, 1.0, smoothstep(-0.2, 0.15, plates + 0.5 * noise(vec3(dir * 1.7, lr * 2.0 + 20.0))));
        iris *= mix(0.7, 1.15, abs(dir.y));  // shadowed to either side of the slit

        // The burning lip of the slit, and flamelets torn off it and flung outward.
        float sgn = q.x / sqrt(q.x * q.x + 0.0004);
        float lick = ridged(vec3(q.y * 20.0 + sway.x * 1.5, sgn * 2.5, dp * 9.0 - t * LIP_FLOW), 3);
        float lip = 0.7 + noise(vec3(q * vec2(9.0, 12.0), t * 1.4)) * 1.6;
        iris += exp(-dp * 32.0) * clamp(lip, 0.15, 1.5) * 1.05 + exp(-dp * 11.0) * 0.14;
        iris += lick * exp(-dp * 12.0) * 0.8;
        iris *= 1.0 + 0.3 * flare;

        float ragged = fbm(vec3(dir * 2.5, t * 0.25 + 11.0), 2) * 0.3;
        float disc = smoothstep(1.2, 0.7, rd + ragged) * smoothstep(-0.2, 0.5, shape);
        heat = mix(heat, iris, disc);
        heat *= 1.0 - smoothstep(0.006, -0.006, dPup);  // the void
    }

    vec3 col = fire(heat);

    // ---- haze lit from within, and rising embers --------------------------
    float open = 1.0 - clamp(heat * 3.0, 0.0, 1.0);
    if (open > 0.0) {
        float smoke = fbm(vec3(p * 1.8 + vec2(0.0, -t * 0.06), t * 0.05), 4);
        float glow = exp(-beyond * 3.2) * (1.0 - 0.6 * smoothstep(0.6, 1.3, abs(p.x)));
        col += vec3(0.20, 0.045, 0.006) * glow * max(0.55 + smoke * 1.5, 0.0) * (1.0 + flare * 0.5) * open;
        float emberMask = exp(-beyond * 2.0) * smoothstep(-0.45, 0.15, p.y);
        col += embers(p, t) * emberMask * open;
    }

    vec2 sp = gl_FragCoord.xy / uRes - 0.5;
    col *= 1.0 - dot(sp, sp) * 0.7;  // vignette
    col = min(col, vec3(1.0));

    // Dither away banding in the dark gradients.
    col += (float(hash3(ivec3(ivec2(gl_FragCoord.xy), int(t * 60.0) & 1023)) & 0xffffu) / 65535.0 - 0.5) / 255.0;

    fragColor = vec4(col, 1.0);
}
