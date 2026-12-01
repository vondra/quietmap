// A pixel's level distributions on the card in f32, at the map's resolution, a warp a task:
// popup/src/distribution.rs (the level's distribution on a grid of whole decibels, a line's values
// added in runs that share a bin) and popup/src/percentiles.rs (a layer's lines in one group of hours
// and weather state over its steady energy). The warp's 32 lanes share each step (a line's values,
// the source bins of a sum); a layer's distributions live in shared memory, the place's in the lanes'
// registers. The CPU (f64) is the
// reference; `qm-paint-gpu check-loudness` measures the port. The host writes the LOUD_* tables
// (paint-gpu/src/loudness.rs) from the Rust ones.

// A pixel's input (floats, the host's `pack`): per layer its steady energy per period and its line
// count, then each line (the host's LOUD_LINE_FLOATS: energy per period, its mean in each weather
// state per period, lambda per period, hourly profile (-1 none), duty per period (NaN none), its
// passes in progress per period (NaN none)); then per curve (the layers' and the place's) and
// period the spectrum's third-octave levels at 0 dB(A) (the first NaN: no spectrum).
static_assert(LOUD_LINE_FLOATS == 4 * PERIODS + PERIODS * LOUD_STATES + 1, "LoudLine reads the host's packed line");
#define LOUD_CURVES (LOUD_LAYERS + 1)
#define LOUD_LAST (LOUD_BINS - 1)
// A line's values: a Kurze line's nodes, or a distribution's bins and its silence.
#define LOUD_VALUES_MAX (LOUD_NODES > LOUD_BINS + 1 ? LOUD_NODES : LOUD_BINS + 1)
#define LOUD_LANES 32
#define LOUD_FULL_MASK 0xffffffffu
// The most values one lane sums.
#define LOUD_CHUNK ((LOUD_VALUES_MAX + LOUD_LANES - 1) / LOUD_LANES)

// distribution.rs Distribution: per bin its share of the time and that share times its moments'
// mean intensity, and the share in silence. Only the bins from `low` to `high` are read (none when
// low > high).
struct LoudDistribution {
    float silent;
    int low, high;
    float bins[LOUD_BINS][2];
    // Bin `b`, the `k`-th that a lane reads of it (b = low + lane + LOUD_LANES * k).
    __device__ const float* bin(int b, int k) const { return bins[b]; }
};

// The bins a lane reads of a distribution: bin `low + lane + LOUD_LANES * k` in `bins[k]`, its silence
// and range in every lane. The place's distribution lives so in each lane's registers, which leaves a
// warp's shared memory two distributions and a line's values.
#define LOUD_LANE_BINS ((LOUD_BINS + LOUD_LANES - 1) / LOUD_LANES)
struct LoudLaneBins {
    float silent;
    int low, high;
    float bins[LOUD_LANE_BINS][2];
    __device__ const float* bin(int b, int k) const { return bins[k]; }
};

// A line's values: intensities relative to a scale, ascending, each with its share of the time; and
// from each value up the sums of the shares and of the shares times the values (from the top, so a
// rare loud pass keeps its share in f32, where distribution.rs LineValues sums from the bottom in
// f64).
struct LoudValues {
    int count;
    float value[LOUD_VALUES_MAX];
    float shares_from[LOUD_VALUES_MAX + 1];
    float weighted_from[LOUD_VALUES_MAX + 1];
};

// One warp's shared working memory: a layer's distribution in two buffers and a line's values.
struct LoudWarp {
    LoudDistribution layer[2];
    LoudValues values;
};

// Distribution::bin: the nearest grid level, the lowest bin holding what lies under the grid.
__device__ __forceinline__ int loud_bin(float level_db) {
    float position = rintf((level_db - LOUD_LEVEL_MIN_DB) * (1.0f / LOUD_BIN_DB));
    return position <= 0.0f ? 0 : (position >= (float)LOUD_LAST ? LOUD_LAST : (int)position);
}

// Fast bin lookup directly from linear intensity using hardware log2f (~1e-6 dB accuracy at 2 dB bins).
__device__ __forceinline__ int loud_bin_intensity(float intensity) {
    return loud_bin(3.010299956639812f * __log2f(intensity));
}

// The intensity at a bin's upper edge (precomputed host table in L1-cached global memory).
__device__ __forceinline__ float loud_ceiling(int bin) {
    return LOUD_CEILING[bin];
}

// `v`'s sums from the top of its values' `shares` (`v.shares_from` itself may hold them): each lane
// sums a chunk from its top, then adds the chunks above it.
__device__ void loud_sums_from_top(LoudValues& v, const float* shares, int lane) {
    int count = v.count, chunk = (count + LOUD_LANES - 1) / LOUD_LANES;
    int first = min(lane * chunk, count), end = min(first + chunk, count);
    float own_shares[LOUD_CHUNK], own_weighted[LOUD_CHUNK];
    float total_shares = 0.0f, total_weighted = 0.0f;
    for (int k = end - 1; k >= first; k--) {
        total_shares += shares[k];
        total_weighted += shares[k] * v.value[k];
        own_shares[k - first] = total_shares;
        own_weighted[k - first] = total_weighted;
    }
    // Each lane's total with every lane's above it, then the lanes above alone.
    float with_above = total_shares, weighted_with_above = total_weighted;
    for (int offset = 1; offset < LOUD_LANES; offset <<= 1) {
        float s = __shfl_down_sync(LOUD_FULL_MASK, with_above, offset);
        float w = __shfl_down_sync(LOUD_FULL_MASK, weighted_with_above, offset);
        if (lane + offset < LOUD_LANES) {
            with_above += s;
            weighted_with_above += w;
        }
    }
    float above = __shfl_down_sync(LOUD_FULL_MASK, with_above, 1);
    float weighted_above = __shfl_down_sync(LOUD_FULL_MASK, weighted_with_above, 1);
    if (lane == LOUD_LANES - 1) above = weighted_above = 0.0f;
    __syncwarp();
    for (int k = first; k < end; k++) {
        v.shares_from[k] = own_shares[k - first] + above;
        v.weighted_from[k] = own_weighted[k - first] + weighted_above;
    }
    if (lane == 0) v.shares_from[count] = v.weighted_from[count] = 0.0f;
    __syncwarp();
}

// distribution.rs first_at_or_above: the first value from `from` reaching `limit`, galloping.
__device__ __forceinline__ int loud_first_at_or_above(const LoudValues& v, int from, float limit) {
    int low = from, step = 1;
    while (low + step - 1 < v.count && v.value[low + step - 1] < limit) {
        low += step;
        step *= 2;
    }
    int high = min(low + step - 1, v.count);
    while (low < high) {
        int middle = (low + high) / 2;
        if (v.value[middle] < limit) low = middle + 1;
        else high = middle;
    }
    return low;
}

// Distribution::runs into `out` (one lane, adding atomically): a moment at `intensity` (0 silent)
// with share `share` and each of `v`'s values times `scale` (above 0) added, each bin's run of values
// summed at once.
__device__ void loud_add_runs(LoudDistribution& out, float intensity, float share, const LoudValues& v, float scale) {
    int from = 0;
    if (intensity <= 0.0f) {
        while (from < v.count && v.value[from] <= 0.0f) from++;
        if (from > 0) atomicAdd(&out.silent, share * (v.shares_from[0] - v.shares_from[from]));
    }
    if (from == v.count) return;
    int bin = loud_bin_intensity(intensity + scale * v.value[from]);
    float ceiling = loud_ceiling(bin);
    while (true) {
        int to = bin == LOUD_LAST ? v.count : loud_first_at_or_above(v, from + 1, (ceiling - intensity) / scale);
        float shares = v.shares_from[from] - v.shares_from[to];
        float weighted = scale * (v.weighted_from[from] - v.weighted_from[to]);
        atomicAdd(&out.bins[bin][0], share * shares);
        atomicAdd(&out.bins[bin][1], share * (intensity * shares + weighted));
        from = to;
        if (from >= v.count) break;
        float value = v.value[from];
        do {
            bin++;
            ceiling *= LOUD_STEP_LINEAR;
        } while (!(bin == LOUD_LAST || intensity + scale * value < ceiling));
    }
}

// Distribution::with_line: `d` with an independent line (`v` times `scale`) added at every moment,
// into `out`: the bins the sums can reach cleared (one more each side for the runs' rounding), then
// each lane adds its share of `d`'s bins, the first lane its silence too.
template <class Bins>
__device__ void loud_with_line(const Bins& d, const LoudValues& v, float scale, LoudDistribution& out, int lane) {
    int low = LOUD_BINS, high = -1, count = v.count;
    if (count > 0) {
        float top = scale * v.value[count - 1];
        if (d.silent > 0.0f) {
            int first = 0;
            while (first < count && v.value[first] <= 0.0f) first++;
            if (first < count) {
                low = loud_bin_intensity(scale * v.value[first]);
                high = loud_bin_intensity(top);
            }
        }
        if (d.low <= d.high) {
            float floor = d.low == 0 ? 0.0f : loud_ceiling(d.low - 1);
            float ceiling = d.high == LOUD_LAST ? QM_INFINITY : loud_ceiling(d.high);
            low = min(low, loud_bin_intensity(floor + scale * v.value[0]));
            high = max(high, loud_bin_intensity(ceiling + top));
        }
    }
    if (low <= high) {
        low = max(low - 1, 0);
        high = min(high + 1, LOUD_LAST);
    }
    for (int b = low + lane; b <= high; b += LOUD_LANES) out.bins[b][0] = out.bins[b][1] = 0.0f;
    if (lane == 0) {
        out.silent = 0.0f;
        out.low = low;
        out.high = high;
    }
    __syncwarp();
    // Single-point source distribution (pure silence or one steady bin, always hit on a layer's
    // first moving line): scatter all values of `v` across all 32 lanes in parallel.
    bool single_silent = d.silent > 0.0f && d.low > d.high;
    bool single_bin = d.silent <= 0.0f && d.low == d.high;
    if (single_silent || single_bin) {
        float base_i = 0.0f, base_sh = d.silent;
        if (single_bin) {
            const float* bin0 = d.bin(d.low, 0);
            float b0 = __shfl_sync(LOUD_FULL_MASK, bin0[0], 0);
            float b1 = __shfl_sync(LOUD_FULL_MASK, bin0[1], 0);
            base_sh = b0;
            base_i = b0 > 0.0f ? b1 / b0 : 0.0f;
        }
        if (base_sh > 0.0f) {
            for (int k = lane; k < count; k += LOUD_LANES) {
                float sh = base_sh * (v.shares_from[k] - v.shares_from[k + 1]);
                if (sh <= 0.0f) continue;
                float tot = base_i + scale * v.value[k];
                if (tot <= 0.0f) {
                    atomicAdd(&out.silent, sh);
                } else {
                    int b = loud_bin_intensity(tot);
                    atomicAdd(&out.bins[b][0], sh);
                    atomicAdd(&out.bins[b][1], sh * tot);
                }
            }
        }
        __syncwarp();
        return;
    }
    // Two-state on-off event (`v = [0, 1/duty]`): the off-state keeps each bin's exact position
    // without calling log or binary search, and the on-state scatters to one bin per input bin.
    if (count == 2 && v.value[0] <= 0.0f && v.value[1] > 0.0f) {
        float off_sh = v.shares_from[0] - v.shares_from[1];
        float on_sh = v.shares_from[1];
        float on_add = scale * v.value[1];
        if (lane == 0 && d.silent > 0.0f) {
            if (off_sh > 0.0f) atomicAdd(&out.silent, d.silent * off_sh);
            if (on_sh > 0.0f) {
                int dst = loud_bin_intensity(on_add);
                atomicAdd(&out.bins[dst][0], d.silent * on_sh);
                atomicAdd(&out.bins[dst][1], d.silent * on_sh * on_add);
            }
        }
#pragma unroll
        for (int k = 0; k < LOUD_LANE_BINS; k++) {
            int b = d.low + lane + LOUD_LANES * k;
            if (b > d.high) break;
            const float* bin = d.bin(b, k);
            float sh = bin[0];
            if (sh <= 0.0f) continue;
            float wi = bin[1];
            if (off_sh > 0.0f) {
                atomicAdd(&out.bins[b][0], sh * off_sh);
                atomicAdd(&out.bins[b][1], wi * off_sh);
            }
            if (on_sh > 0.0f) {
                int dst = loud_bin_intensity(wi / sh + on_add);
                atomicAdd(&out.bins[dst][0], sh * on_sh);
                atomicAdd(&out.bins[dst][1], (wi + sh * on_add) * on_sh);
            }
        }
        __syncwarp();
        return;
    }
    if (lane == 0 && d.silent > 0.0f) loud_add_runs(out, 0.0f, d.silent, v, scale);
#pragma unroll
    for (int k = 0; k < LOUD_LANE_BINS; k++) {
        int b = d.low + lane + LOUD_LANES * k;
        if (b > d.high) break;
        const float* bin = d.bin(b, k);
        if (bin[0] > 0.0f) loud_add_runs(out, bin[1] / bin[0], bin[0], v, scale);
    }
    __syncwarp();
}

// Distribution::over on silence: every moment at `intensity` (silence at none).
__device__ void loud_steady(float intensity, LoudLaneBins& out) {
    out.silent = intensity > 0.0f ? 0.0f : 1.0f;
    out.low = LOUD_BINS;
    out.high = -1;
    if (intensity > 0.0f) {
        out.low = out.high = loud_bin_intensity(intensity);
        out.bins[0][0] = 1.0f;
        out.bins[0][1] = intensity;
    }
}

__device__ void loud_steady(float intensity, LoudDistribution& out, int lane) {
    if (lane == 0) {
        out.silent = 0.0f;
        out.low = LOUD_BINS;
        out.high = -1;
        if (intensity > 0.0f) {
            int bin = loud_bin_intensity(intensity);
            out.bins[bin][0] = 1.0f;
            out.bins[bin][1] = intensity;
            out.low = out.high = bin;
        } else {
            out.silent = 1.0f;
        }
    }
    __syncwarp();
}

// Adds a deterministic steady intensity `floor > 0` to `other`, writing directly into `out` across
// all 32 lanes without building a `LoudValues` prefix table.
__device__ void loud_add_steady(float floor, const LoudDistribution& other, LoudDistribution& out, int lane) {
    int floor_bin = loud_bin_intensity(floor);
    int low = floor_bin;
    int high = floor_bin;
    if (other.low <= other.high) {
        float top = other.high == LOUD_LAST ? QM_INFINITY : loud_ceiling(other.high);
        high = max(high, loud_bin_intensity(floor + top));
    }
    low = max(low - 1, 0);
    high = min(high + 1, LOUD_LAST);
    for (int b = low + lane; b <= high; b += LOUD_LANES) out.bins[b][0] = out.bins[b][1] = 0.0f;
    if (lane == 0) {
        out.silent = 0.0f;
        out.low = low;
        out.high = high;
        if (other.silent > 0.0f) {
            out.bins[floor_bin][0] = other.silent;
            out.bins[floor_bin][1] = other.silent * floor;
        }
    }
    __syncwarp();
    for (int b = other.low + lane; b <= other.high; b += LOUD_LANES) {
        float sh = other.bins[b][0];
        if (sh <= 0.0f) continue;
        float wi = other.bins[b][1];
        int dst = loud_bin_intensity(floor + wi / sh);
        atomicAdd(&out.bins[dst][0], sh);
        atomicAdd(&out.bins[dst][1], sh * floor + wi);
    }
    __syncwarp();
}

// Distribution::with_distribution: `d` with an independent `other` added, its levels (and its
// silence, a value of nothing) as a line's values in `v`, gathered in order by the lanes.
__device__ void loud_with_distribution(const LoudLaneBins& d, const LoudDistribution& other, LoudValues& v,
                                       LoudDistribution& out, int lane) {
    int count = 0;
    if (other.silent > 0.0f) {
        if (lane == 0) {
            v.value[0] = 0.0f;
            v.shares_from[0] = other.silent;
        }
        count = 1;
    }
    for (int start = other.low; start <= other.high; start += LOUD_LANES) {
        int b = start + lane;
        bool held = b <= other.high && other.bins[b][0] > 0.0f;
        unsigned ballot = __ballot_sync(LOUD_FULL_MASK, held);
        if (held) {
            int at = count + __popc(ballot & ((1u << lane) - 1u));
            v.value[at] = other.bins[b][1] / other.bins[b][0];
            v.shares_from[at] = other.bins[b][0];
        }
        count += __popc(ballot);
    }
    if (lane == 0) v.count = count;
    __syncwarp();
    loud_sums_from_top(v, v.shares_from, lane);
    loud_with_line(d, v, 1.0f, out, lane);
}

// `d`'s bins into the lanes' registers; `d` may be overwritten after.
__device__ void loud_to_lanes(const LoudDistribution& d, LoudLaneBins& out, int lane) {
    out.silent = d.silent;
    out.low = d.low;
    out.high = d.high;
#pragma unroll
    for (int k = 0; k < LOUD_LANE_BINS; k++) {
        int b = d.low + lane + LOUD_LANES * k;
        if (b > d.high) break;
        out.bins[k][0] = d.bins[b][0];
        out.bins[k][1] = d.bins[b][1];
    }
    __syncwarp();
}

// Where `lambda` falls in the quantiles' table: its row and the fraction toward the next, the same at
// every node (AtProbabilities::relative_intensities takes the logarithm once too).
struct LoudRow {
    int row;
    float fraction;
};

__device__ __forceinline__ LoudRow loud_row(float lambda) {
    float position = clampf(__log2f(lambda * (1.0f / LOUD_LAMBDA_MIN)) * (0.3010299956639812f * LOUD_STEPS_PER_DECADE), 0.0f,
                            (float)(LOUD_ROWS_COUNT - 1));
    int row = (int)floorf(position);
    return LoudRow{row, position - (float)row};
}

// physics/src/percentile.rs AtProbabilities::relative_intensities for node `k` (the probabilities
// of distribution.rs nodes, then the table's last quantile's and the held test's), the parts that
// hang on lambda alone (`at_top`, `passing_top`, `at`, its place in the table) given. The table is
// row-major, so the lanes' nodes read one row's neighbouring entries.
__device__ float loud_relative_intensity(float lambda, int k, float at_top, float passing_top, LoudRow at) {
    if (isinf(lambda)) return 1.0f;
    if (lambda <= 0.0f) return 0.0f;
    if (lambda >= LOUD_SIMULATED_LAMBDA_MAX) {
        float deviation = rsqrtf(2.0f * QM_PI * lambda);
        return fmaxf(1.0f + deviation * LOUD_NORMAL[k], 0.0f);
    }
    if (LOUD_TAIL[k]) {
        float s = -LOUD_LN_P[k] / (2.0f * lambda);
        return at_top + 1.0f / (lambda * QM_PI * (1.0f + s * s)) - passing_top;
    }
    if (lambda < LOUD_LAMBDA_MIN) return lambda * (1.0f / LOUD_LAMBDA_MIN) * __expf(LOUD_ROWS[k]);
    float low = LOUD_ROWS[at.row * LOUD_ROW_NODES + k];
    float high = LOUD_ROWS[min(at.row + 1, LOUD_ROWS_COUNT - 1) * LOUD_ROW_NODES + k];
    return __expf(low + at.fraction * (high - low));
}

// The parts of a sparse line's intensity above the table that hang on lambda alone: its intensity
// at the table's last quantile and that quantile's passing term.
__device__ void loud_top(float lambda, LoudRow at, float* at_top, float* passing_top) {
    *at_top = 0.0f;
    *passing_top = 0.0f;
    if (isinf(lambda) || lambda <= 0.0f || lambda >= LOUD_SIMULATED_LAMBDA_MAX) return;
    *at_top = loud_relative_intensity(lambda, LOUD_TOP_NODE, 0.0f, 0.0f, at);
    float s = -LOUD_LN_P[LOUD_TOP_NODE] / (2.0f * lambda);
    *passing_top = 1.0f / (lambda * QM_PI * (1.0f + s * s));
}

// percentiles.rs Line::shape's values: Kurze's quantiles at `lambda` relative to the line's mean,
// the lanes a node each in turn.
__device__ void loud_kurze(float lambda, LoudValues& v, int lane) {
    float at_top, passing_top;
    LoudRow at = loud_row(lambda);
    loud_top(lambda, at, &at_top, &passing_top);
    for (int k = lane; k < LOUD_NODES; k += LOUD_LANES) {
        v.value[k] = loud_relative_intensity(lambda, k, at_top, passing_top, at);
        v.shares_from[k] = LOUD_SHARES[k];
    }
    if (lane == 0) v.count = LOUD_NODES;
    __syncwarp();
    loud_sums_from_top(v, v.shares_from, lane);
}

// percentiles.rs HELD_EXCEEDED: the intensity a line of `lambda` exceeds a thousandth of the time,
// relative to its mean.
__device__ float loud_exceeded(float lambda) {
    float at_top, passing_top;
    LoudRow at = loud_row(lambda);
    loud_top(lambda, at, &at_top, &passing_top);
    return loud_relative_intensity(lambda, LOUD_HELD_NODE, at_top, passing_top, at);
}

// An event's values relative to its mean: silent off its duty, its mean over the duty on it.
__device__ void loud_event(float duty, LoudValues& v, int lane) {
    if (lane == 0) {
        v.count = 2;
        v.value[0] = 0.0f;
        v.value[1] = 1.0f / duty;
        v.shares_from[0] = 1.0f - duty;
        v.shares_from[1] = duty;
    }
    __syncwarp();
    loud_sums_from_top(v, v.shares_from, lane);
}

// distribution.rs pass_values: a stream of passes of one level of which `mean` are in progress on
// average, relative to its mean: the numbers in progress, Poisson, each at the mean over `mean`, up
// to the one whose next share falls under LOUD_PASS_TAIL of the time (the cores' a moment in 1e12:
// no f32 share sees the difference) or the values' room ends; that one takes the shares and the
// mean of the 64 numbers from it, summed (what is left of the time, as the cores take it, is a
// difference no f32 holds). The lanes a number each in turn, the first lane the last one.
__device__ void loud_passes(float mean, LoudValues& v, int lane) {
    float ln_mean = __logf(mean);
    const float ln_tail = -20.72326583694641f; // ln(1e-9) = ln(LOUD_PASS_TAIL)
    int last = max(1, (int)ceilf(mean));
    while (last < LOUD_VALUES_MAX - 1
           && -mean + (float)(last + 1) * ln_mean - lgammaf((float)(last + 2)) > ln_tail) last++;
    for (int k = lane; k < last; k += LOUD_LANES) {
        v.value[k] = (float)k / mean;
        v.shares_from[k] = __expf(-mean + (float)k * ln_mean - lgammaf((float)(k + 1)));
    }
    if (lane == 0) {
        float share = expf(-mean + (float)last * ln_mean - lgammaf((float)(last + 1)));
        float left = 0.0f, energy = 0.0f;
        for (int k = last; k < last + 64 && share > 0.0f; k++) {
            left += share;
            energy += share * (float)k / mean;
            share *= mean / (float)(k + 1);
        }
        v.count = last + 1;
        v.value[last] = left > 0.0f ? energy / left : (float)last / mean;
        v.shares_from[last] = left;
    }
    __syncwarp();
    loud_sums_from_top(v, v.shares_from, lane);
}

// One line of a packed layer.
struct LoudLine {
    const float* f;
    __device__ float energy(int p) const { return f[p]; }
    __device__ float mean(int p, int state) const { return f[PERIODS + p * LOUD_STATES + state]; }
    __device__ float lambda(int p) const { return f[PERIODS + PERIODS * LOUD_STATES + p]; }
    __device__ int profile() const { return (int)f[2 * PERIODS + PERIODS * LOUD_STATES]; }
    __device__ float duty(int p) const { return f[2 * PERIODS + PERIODS * LOUD_STATES + 1 + p]; }
    __device__ float passing(int p) const { return f[3 * PERIODS + PERIODS * LOUD_STATES + 1 + p]; }
    // percentiles.rs Line::shape of a stream of passes (`passing` not NaN): it moves the level
    // whenever it sounds, as an event does, unless so many are in progress that it holds its mean.
    __device__ bool passes_move(int p) const {
        float passing = this->passing(p);
        return passing > 0.0f && passing < LOUD_PASSES_HOLD_MEAN;
    }
    // The line's flow in group `group` of period `p` against the period's mean (percentiles.rs
    // hour_factor over the group's hours).
    __device__ float factor(int p, int group) const {
        int profile = this->profile();
        return profile >= 0 ? LOUD_FACTOR[(profile * PERIODS + p) * LOUD_GROUPS_MAX + group] : 1.0f;
    }
};

// Warp-wide sum across all 32 lanes (every lane receives the same result).
__device__ __forceinline__ float warp_sum_all(float v) {
#pragma unroll
    for (int off = 16; off > 0; off >>= 1) v += __shfl_xor_sync(LOUD_FULL_MASK, v, off);
    return v;
}

// Where each layer's lines begin in a pixel's input and how many; whether any line follows the
// hours (parallelized across warp lanes).
__device__ bool loud_layers(const float* in, int* start, int* count, int lane) {
    bool profiled = false;
    int at = 0;
    for (int l = 0; l < LOUD_LAYERS; l++) {
        int c = (int)in[at + PERIODS];
        count[l] = c;
        start[l] = at + PERIODS + 1;
        bool has_prof = false;
        for (int i = lane; i < c; i += LOUD_LANES) {
            if (LoudLine{in + start[l] + i * LOUD_LINE_FLOATS}.profile() >= 0) {
                has_prof = true;
                break;
            }
        }
        if (__any_sync(LOUD_FULL_MASK, has_prof)) profiled = true;
        at = start[l] + c * LOUD_LINE_FLOATS;
    }
    return profiled;
}

// percentiles.rs moment: one layer's energy that holds steady in group `group` of period `p` and
// weather state `state` (its `steady` energy, the lines that hold their mean, those whose loud
// moments stay under a hundredth of it), and whether a line moves; `held` is the energy the held
// test compares against. Parallelized across all 32 warp lanes; every lane receives the same outputs.
__device__ float loud_floor(const float* lines, int count, float steady, int p, int group, int state, int lane, float* held,
                            bool* moves) {
    float floor_part = lane == 0 ? steady : 0.0f;
    float cand_part = 0.0f;
    bool moved = false;
    for (int i = lane; i < count; i += LOUD_LANES) {
        LoudLine line{lines + i * LOUD_LINE_FLOATS};
        float factor = line.factor(p, group);
        float mean = line.mean(p, state) * factor;
        if (line.energy(p) <= 0.0f || mean <= 0.0f) continue;
        float duty = line.duty(p);
        if (!isnan(duty)) {
            if (duty > 0.0f) moved = true;
            continue;
        }
        if (!isnan(line.passing(p))) {
            if (line.passes_move(p)) moved = true;
            else floor_part += mean;
            continue;
        }
        if (line.lambda(p) * factor >= LOUD_HOLDS_MEAN_LAMBDA) floor_part += mean;
        else cand_part += mean;
    }
    float floor = warp_sum_all(floor_part);
    float candidates = warp_sum_all(cand_part);
    *held = floor + candidates;
    if (candidates > 0.0f) {
        float extra_part = 0.0f;
        for (int i = lane; i < count; i += LOUD_LANES) {
            LoudLine line{lines + i * LOUD_LINE_FLOATS};
            float factor = line.factor(p, group);
            float mean = line.mean(p, state) * factor;
            float lambda = line.lambda(p) * factor;
            if (line.energy(p) <= 0.0f || mean <= 0.0f || !isnan(line.duty(p)) || !isnan(line.passing(p))
                || lambda >= LOUD_HOLDS_MEAN_LAMBDA) continue;
            if (mean * loud_exceeded(lambda) < LOUD_HELD_SHARE * *held) extra_part += mean;
            else moved = true;
        }
        floor += warp_sum_all(extra_part);
    }
    *moves = __any_sync(LOUD_FULL_MASK, moved);
    return floor;
}

// percentiles.rs layer_states, a warp a weather state (`state`; the warp's place among the block's
// `warps` is its warp index): the layer's floor (loud_floor's, with its `held` and `moves`), then its
// moving lines added in moment()'s order (the events and the streams of passes, then the others); returns which of the warp's
// `layer` holds the result. A line's values hang on its duty or its lambda alone, never on the state
// (layer_states shares the shapes alike): the lines come the block's warp count at a time, each made
// once by one warp in its `values` for every warp that adds it (`adders`, a bit a warp). When
// `invariant` is true (every line of this layer has equal means across all states), all warps still
// build line shapes in parallel while only warp 0 convolves into `warps[0].layer[own]`. Every warp
// of the block calls this alike: its barriers are the block's.
__device__ int loud_layer(const float* lines, int count, float floor, float held, bool moves, int p, int group, int state,
                          bool invariant, LoudWarp* warps, u32* adders, int lane) {
    int warp = threadIdx.x / LOUD_LANES, block_states = blockDim.x / LOUD_LANES;
    LoudWarp& w = warps[warp];
    if (!invariant || warp == 0) loud_steady(floor, w.layer[0], lane);
    int now = 0;
    if (!__syncthreads_or(moves)) return now;
    for (int pass = 0; pass < 2; pass++) {
        for (int first = 0; first < count; first += block_states) {
            if (threadIdx.x < block_states) adders[threadIdx.x] = 0u;
            __syncthreads();
            if ((!invariant || warp == 0) && lane < block_states && first + lane < count) {
                LoudLine line{lines + (first + lane) * LOUD_LINE_FLOATS};
                float factor = line.factor(p, group);
                float mean = line.mean(p, state) * factor;
                float duty = line.duty(p), lambda = line.lambda(p) * factor;
                // The one-state loop's tests as they were, negated (a NaN skips alike).
                bool adds = moves && !(line.energy(p) <= 0.0f || mean <= 0.0f);
                bool passes = !isnan(line.passing(p));
                if (pass == 0) {
                    adds = adds && (passes ? line.passes_move(p) : !(isnan(duty) || duty <= 0.0f));
                } else {
                    adds = adds && !(!isnan(duty) || passes || lambda >= LOUD_HOLDS_MEAN_LAMBDA)
                        && !(mean * loud_exceeded(lambda) < LOUD_HELD_SHARE * held);
                }
                if (adds) {
                    if (invariant) adders[lane] = 1u;
                    else atomicOr(&adders[lane], 1u << warp);
                }
            }
            __syncthreads();
            // This warp's line of the run: its values for the states that add it.
            if (adders[warp] != 0u) {
                LoudLine line{lines + (first + warp) * LOUD_LINE_FLOATS};
                if (pass == 1) loud_kurze(line.lambda(p) * line.factor(p, group), w.values, lane);
                else if (isnan(line.passing(p))) loud_event(line.duty(p), w.values, lane);
                else loud_passes(line.passing(p), w.values, lane);
            }
            __syncthreads();
            if (!invariant || warp == 0) {
                for (int k = 0; k < block_states && first + k < count; k++) {
                    if (!((adders[k] >> warp) & 1u)) continue;
                    LoudLine line{lines + (first + k) * LOUD_LINE_FLOATS};
                    float mean = line.mean(p, state) * line.factor(p, group);
                    loud_with_line(w.layer[now], warps[k].values, mean, w.layer[1 - now], lane);
                    now = 1 - now;
                }
            }
            // The next run's values overwrite these once every state has added them.
            __syncthreads();
        }
    }
    if (invariant) {
        if (warp == 0 && lane == 0) adders[0] = (u32)now;
        __syncthreads();
        return (int)adders[0];
    }
    return now;
}
