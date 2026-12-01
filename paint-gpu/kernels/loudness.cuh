// A painted pixel's loudness on the card in f32, at the map's resolution, after distribution.cuh:
// each state's layers into the period's mixtures, the place's their sum from the steady layers'
// energy (popup/src/percentiles.rs layered_distributions); then each mixture on its curve
// (popup/src/loudness.rs loudness), ISO 532-1 (physics/src/loudness.rs) at the whole decibels the
// levels need. Two kernels: the mixtures a warp a task, then the loudness a block a pixel.

// The floats of a pixel's mixtures: per period and curve (the layers', then the place's) and bin
// its share of the time and that share times its mean intensity.
#define LOUD_MIXTURE_FLOATS (PERIODS * LOUD_CURVES * LOUD_BINS * 2)

// Adds `d` times `weight` into a mixture's bins, the lanes a bin each in turn.
template <class Bins>
__device__ void loud_accumulate(float* mixture, const Bins& d, float weight, int lane) {
#pragma unroll
    for (int k = 0; k < LOUD_LANE_BINS; k++) {
        int b = d.low + lane + LOUD_LANES * k;
        if (b > d.high) break;
        const float* bin = d.bin(b, k);
        if (bin[0] > 0.0f) {
            atomicAdd(&mixture[2 * b], weight * bin[0]);
            atomicAdd(&mixture[2 * b + 1], weight * bin[1]);
        }
    }
    // The next layer may overwrite the shared distribution from lane 0.
    __syncwarp();
}

// The pixels' mixtures: a block a pixel's period and group of hours (`tasks[first + blockIdx.x]`,
// pixel * LOUD_PERIOD_GROUPS + its LOUD_PERIOD_GROUP_* index), a warp each of the period's distinct
// weather states (`runs`, a task's LOUD_STATES first states of its runs of equal states, then their
// lengths: a state equal to the one before is that one's, which adds it with its time), each layer's
// distribution and the place's added with the states' share of the period into the pixel's mixtures,
// which start at zero. A block of n states takes n warps and n warps' shared memory; two of ten fit a
// multiprocessor of 64 KB (29,680 bytes of shared memory each, and 96 registers a thread by ptxas
// 12.9 for compute capability 7.0 to 12.0).
static_assert(2 * LOUD_STATES * (sizeof(LoudWarp) + sizeof(u32)) <= 64 * 1024, "two mixtures blocks fit 64 KB");

// The bytes of a state's warp, which the host sizes the blocks' shared memory by.
extern "C" __global__ void loud_struct_sizes(u64* out) {
    out[0] = sizeof(LoudWarp);
}
extern "C" __global__ void __launch_bounds__(LOUD_STATES * LOUD_LANES, 2) pixel_mixtures(const float* input,
        const u64* offsets, const u32* tasks, const unsigned char* runs, u32 first, float* mixtures) {
    extern __shared__ LoudWarp warps[];
    int lane = threadIdx.x % LOUD_LANES, warp = threadIdx.x / LOUD_LANES, block_states = blockDim.x / LOUD_LANES;
    u32* adders = (u32*)(warps + block_states);
    LoudWarp& w = warps[warp];
    u32 task = tasks[first + blockIdx.x];
    const unsigned char* run = runs + (u64)(first + blockIdx.x) * LOUD_RUN_BYTES;
    int state = run[warp], repeats = run[LOUD_STATES + warp];
    u8 const_mask = run[2 * LOUD_STATES];
    u32 pixel = task / LOUD_PERIOD_GROUPS;
    int k = task % LOUD_PERIOD_GROUPS;
    int p = LOUD_PERIOD_GROUP_PERIOD[k], group = LOUD_PERIOD_GROUP_GROUP[k];
    const float* in = input + offsets[pixel];
    int start[LOUD_LAYERS], count[LOUD_LAYERS];
    bool profiled = loud_layers(in, start, count, lane);
    float base_weight = profiled ? (float)LOUD_GROUP_SLOTS[p * LOUD_GROUPS_MAX + group] / (LOUD_PERIOD_HOURS[p] * LOUD_STATES)
                                 : 1.0f / LOUD_STATES;
    float weight = base_weight * (float)repeats;
    float total_weight = base_weight * (float)LOUD_STATES;
    float* mixture = mixtures + (u64)pixel * LOUD_MIXTURE_FLOATS + (u64)p * LOUD_CURVES * LOUD_BINS * 2;
    // What holds steady in every layer at once, then the layers that move.
    float floors[LOUD_LAYERS], held[LOUD_LAYERS];
    bool moves[LOUD_LAYERS];
    float floor = 0.0f;
    for (int l = 0; l < LOUD_LAYERS; l++) {
        floors[l] = loud_floor(in + start[l], count[l], in[start[l] - PERIODS - 1 + p], p, group, state, lane, &held[l], &moves[l]);
        if (!moves[l]) floor += floors[l];
    }
    LoudLaneBins whole;
    loud_steady(floor, whole);
    bool whole_empty = floor <= 0.0f;
    bool whole_steady = floor > 0.0f;
    for (int l = 0; l < LOUD_LAYERS; l++) {
        bool invariant = block_states > 1 && (((const_mask >> l) & 1u) != 0u);
        int own = loud_layer(in + start[l], count[l], floors[l], held[l], moves[l], p, group, state, invariant, warps, adders, lane);
        const LoudDistribution& src = invariant ? warps[0].layer[own] : w.layer[own];
        if (!invariant || warp == 0) {
            loud_accumulate(mixture + l * LOUD_BINS * 2, src, invariant ? total_weight : weight, lane);
        }
        if (moves[l]) {
            if (whole_empty) {
                loud_to_lanes(src, whole, lane);
                whole_empty = false;
            } else if (whole_steady) {
                // First moving layer added to a single steady floor: direct shift avoids building LoudValues.
                loud_add_steady(floor, src, w.layer[1 - own], lane);
                loud_to_lanes(w.layer[1 - own], whole, lane);
                whole_steady = false;
            } else {
                // The place's sum with the layer in the layer's other buffer, free until the next layer.
                loud_with_distribution(whole, src, w.values, w.layer[1 - own], lane);
                loud_to_lanes(w.layer[1 - own], whole, lane);
            }
        }
        if (invariant && moves[l]) __syncthreads();
    }
    loud_accumulate(mixture + LOUD_LAYERS * LOUD_BINS * 2, whole, weight, lane);
}

// physics/src/loudness.rs core_loudness and zwicker_loudness_sone: ISO 532-1 of third-octave
// levels (dB).
__device__ float loud_zwicker(const float* levels_in) {
    float levels[LOUD_THIRDS];
    for (int k = 0; k < LOUD_THIRDS; k++) levels[k] = fmaxf(levels_in[k], LOUD_SILENT_DB);
    float corrected[11];
    for (int band = 0; band < 11; band++) {
        float level = levels[band];
        int range = 7;
        for (int r = 0; r < 8; r++) {
            if (level <= LOUD_RAP_MINUS_DLL[r * 11 + band]) {
                range = r;
                break;
            }
        }
        corrected[band] = energy_of_level(level + LOUD_DLL[range * 11 + band]);
    }
    float lowest[3];
    const int first[4] = {0, 6, 9, 11};
    for (int k = 0; k < 3; k++) {
        float sum = 0.0f;
        for (int b = first[k]; b < first[k + 1]; b++) sum += corrected[b];
        lowest[k] = sum > 0.0f ? 10.0f * log10f(sum) : -QM_INFINITY;
    }
    float core[21];
    for (int band = 0; band < 21; band++) core[band] = 0.0f;
    for (int band = 0; band < 20; band++) {
        float level = (band < 3 ? lowest[band] : levels[band + 8]) - LOUD_A0[band];
        if (level > LOUD_LTQ[band]) {
            level -= LOUD_DCB[band];
            const float s = 0.25f;
            core[band] = fmaxf(LOUD_LTQ_THRESH[band] * (sqrtf(sqrtf(1.0f - s + s * energy_of_level(level - LOUD_LTQ[band]))) - 1.0f), 0.0f);
        }
    }
    if (core[0] > 0.0f) {
        float correction = 0.4f + 0.32f * powf(core[0], 0.2f);
        if (correction <= 1.0f) core[0] *= correction;
    }
    float total = 0.0f, z1 = 0.0f, n1 = 0.0f;
    for (int band = 0; band < 21; band++) {
        float upper = LOUD_ZUP[band] + 0.0001f;
        int group = min(max(band - 1, 0), 7);
        float c = core[band];
        int guard = 0;
        while (z1 < upper && guard++ < 64) {
            if (n1 <= c) {
                total += c * (upper - z1);
                z1 = upper;
                n1 = c;
            } else {
                int range = 17;
                for (int r = 0; r < 18; r++) {
                    if (n1 > LOUD_RNS[r]) {
                        range = r;
                        break;
                    }
                }
                float steepness = LOUD_USL[range * 8 + group];
                float n2 = fmaxf(LOUD_RNS[range], c);
                float z2 = z1 + (n1 - n2) / steepness;
                if (z2 > upper) {
                    z2 = upper;
                    n2 = n1 - (z2 - z1) * steepness;
                }
                total += (z2 - z1) * (n1 + n2) / 2.0f;
                z1 = z2;
                n1 = n2;
            }
        }
    }
    return fmaxf(total, 0.0f);
}

// A mixture bin's place on its curve: the curve's step below its level and the fraction above it.
__device__ __forceinline__ int loud_curve_step(float b0, float b1, int p, float* fraction) {
    float level = 10.0f * log10f(b1 / b0) + LOUD_PENALTY_DB[p];
    float position = clampf(level - LOUD_CURVE_LOW_DB, 0.0f, (float)LOUD_CURVE_STEPS);
    int below = min((int)floorf(position), LOUD_CURVE_STEPS - 1);
    *fraction = position - (float)below;
    return below;
}

#define LOUD_CURVE_WORDS ((LOUD_CURVE_STEPS + 32) / 32)
#define LOUD_ACTIVE_BIN_CAP 256
static_assert(LOUD_CURVE_STEPS + 1 <= 512, "curve step fits 9 bits");

// The loudness of each pixel per layer and in total (Nden, sone; 0 for a layer without a spectrum
// or energy) from its mixtures: a block of 32 threads (one warp) a pixel, a period at a time.
// Compacts needed (curve, step) entries into full 32-lane warps for ISO 532-1 evaluation and
// caches active bins so all 32 lanes reduce them without recomputing `log10f`.
extern "C" __global__ void pixel_ndens(const float* input, const u64* offsets, const float* mixtures, u32 pixel_count,
                                       float* ndens) {
    u32 pixel = blockIdx.x;
    if (pixel >= pixel_count) return;
    const float* in = input + offsets[pixel];
    __shared__ float curve[LOUD_CURVES][LOUD_CURVE_STEPS + 1];
    __shared__ u32 needed_bits[LOUD_CURVES][LOUD_CURVE_WORDS];
    __shared__ u16 active_cb[LOUD_ACTIVE_BIN_CAP];
    __shared__ float active_share[LOUD_ACTIVE_BIN_CAP];
    __shared__ float active_frac[LOUD_ACTIVE_BIN_CAP];
    __shared__ bool has_curve[LOUD_CURVES];
    __shared__ int curves_at;
    int t = threadIdx.x;
    if (t == 0) {
        int at = 0;
        for (int l = 0; l < LOUD_LAYERS; l++) {
            int count = (int)in[at + PERIODS];
            at += PERIODS + 1 + count * LOUD_LINE_FLOATS;
        }
        curves_at = at;
    }
    float my_nden = 0.0f;
    __syncwarp();
    int base_curves = curves_at;
    for (int p = 0; p < PERIODS; p++) {
        const float2* mixture = (const float2*)(mixtures + (u64)pixel * LOUD_MIXTURE_FLOATS + (u64)p * LOUD_CURVES * LOUD_BINS * 2);
        if (t < LOUD_CURVES) has_curve[t] = !isnan(in[base_curves + (t * PERIODS + p) * LOUD_THIRDS]);
        for (int k = t; k < LOUD_CURVES * LOUD_CURVE_WORDS; k += LOUD_LANES) {
            needed_bits[k / LOUD_CURVE_WORDS][k % LOUD_CURVE_WORDS] = 0u;
        }
        __syncwarp();
        int active_count = 0;
        // Scan all bins once: record needed curve steps and cache active bins for reduction.
        for (int start = 0; start < LOUD_CURVES * LOUD_BINS; start += LOUD_LANES) {
            int k = start + t;
            bool ok = false;
            int c = 0, below = 0;
            float share = 0.0f, fraction = 0.0f;
            if (k < LOUD_CURVES * LOUD_BINS) {
                c = k / LOUD_BINS;
                if (has_curve[c]) {
                    float2 bin = mixture[k];
                    if (bin.x > 0.0f) {
                        ok = true;
                        share = bin.x;
                        below = loud_curve_step(bin.x, bin.y, p, &fraction);
                        atomicOr(&needed_bits[c][below >> 5], 1u << (below & 31));
                        int above = below + 1;
                        atomicOr(&needed_bits[c][above >> 5], 1u << (above & 31));
                    }
                }
            }
            unsigned ballot = __ballot_sync(LOUD_FULL_MASK, ok);
            if (ok) {
                int slot = active_count + __popc(ballot & ((1u << t) - 1u));
                if (slot < LOUD_ACTIVE_BIN_CAP) {
                    active_cb[slot] = (u16)((c << 9) | below);
                    active_share[slot] = share;
                    active_frac[slot] = fraction;
                }
            }
            active_count += __popc(ballot);
        }
        __syncwarp();
        // Pack all needed (curve, step) points into full 32-lane batches for loud_zwicker.
        u16 my_cb = 0;
        int pending = 0;
        for (int c = 0; c < LOUD_CURVES; c++) {
            if (!has_curve[c]) continue;
            for (int w = 0; w < LOUD_CURVE_WORDS; w++) {
                u32 bits = needed_bits[c][w];
                while (bits != 0u) {
                    int bit = __ffs(bits) - 1;
                    bits &= bits - 1u;
                    int step = (w << 5) + bit;
                    if (t == pending) my_cb = (u16)((c << 9) | step);
                    pending++;
                    if (pending == LOUD_LANES) {
                        int cc = my_cb >> 9, ss = my_cb & 511;
                        const float* shape = in + base_curves + (cc * PERIODS + p) * LOUD_THIRDS;
                        float levels[LOUD_THIRDS];
                        for (int n = 0; n < LOUD_THIRDS; n++) levels[n] = shape[n] + LOUD_CURVE_LOW_DB + (float)ss;
                        curve[cc][ss] = loud_zwicker(levels);
                        pending = 0;
                    }
                }
            }
        }
        if (pending > 0 && t < pending) {
            int cc = my_cb >> 9, ss = my_cb & 511;
            const float* shape = in + base_curves + (cc * PERIODS + p) * LOUD_THIRDS;
            float levels[LOUD_THIRDS];
            for (int n = 0; n < LOUD_THIRDS; n++) levels[n] = shape[n] + LOUD_CURVE_LOW_DB + (float)ss;
            curve[cc][ss] = loud_zwicker(levels);
        }
        __syncwarp();
        // Reduce active bins across all 32 lanes (fallback to mixture scan if > LOUD_ACTIVE_BIN_CAP).
        float lane_mean[LOUD_CURVES];
        for (int c = 0; c < LOUD_CURVES; c++) lane_mean[c] = 0.0f;
        if (active_count <= LOUD_ACTIVE_BIN_CAP) {
            for (int i = t; i < active_count; i += LOUD_LANES) {
                u16 cb = active_cb[i];
                int c = cb >> 9, below = cb & 511;
                float lo = curve[c][below];
                lane_mean[c] += active_share[i] * (lo + (curve[c][below + 1] - lo) * active_frac[i]);
            }
        } else {
            for (int k = t; k < LOUD_CURVES * LOUD_BINS; k += LOUD_LANES) {
                int c = k / LOUD_BINS;
                if (!has_curve[c]) continue;
                float2 bin = mixture[k];
                if (bin.x <= 0.0f) continue;
                float fraction;
                int below = loud_curve_step(bin.x, bin.y, p, &fraction);
                float lo = curve[c][below];
                lane_mean[c] += bin.x * (lo + (curve[c][below + 1] - lo) * fraction);
            }
        }
        for (int c = 0; c < LOUD_CURVES; c++) {
            float mean = warp_sum_all(lane_mean[c]);
            if (t == c) my_nden += LOUD_PERIOD_HOURS[p] * mean / 24.0f;
        }
        __syncwarp();
    }
    if (t < LOUD_CURVES) ndens[(u64)pixel * LOUD_CURVES + t] = my_nden;
}
