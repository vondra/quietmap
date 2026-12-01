// Aircraft box energies and passes at the painter's lattice points: popup/src/aircraft/boxes.rs
// tile_flight_passes and physics/src/doc29/boxes.rs box_sel_at_receiver in single precision, every
// box of a segment (one point's boxes of one tile, file and lattice) a thread, summed per point in
// double.

// The constants (NPD_DISTANCES, LOG10_NPD_DISTANCES_FT, the installation slants, the screening's
// ceiling and slope, PERIOD_SECONDS, ...) come from aircraft.rs aircraft_constants, from the Rust.

#define QM_TAU_F64 6.283185307179586476925286766559

#define BOX_FLAG_SCREENED 1u
#define BOX_FLAG_HELICOPTER 2u
#define BOX_FLAG_SILENT_SHIFT 2u

// tiles::aircraft::AircraftBox at the square's frame (centroids in `box_pos` for coalesced reach
// filtering before loading the rest of the box).
struct FlightBox {
    double centroid_altitude_m;
    double sin_axis, cos_axis;
    double gradient, gradient_spread;
    double length_m;
    double passing[PERIODS];
    float piece_length_m[PERIODS];
    float levels_db[PERIODS][NPD_DISTANCES];
    float tail_levels_db[PERIODS];
    float lg_scaled_distance[NPD_DISTANCES];
    float installation_shares[PERIODS][2][3];
    u32 flags;
    u32 _pad;
};

// One lattice point: where it stands in the square's frame, its altitude, its horizons
// (popup/src/aircraft/horizons.rs Horizons::write_f32), and the NPD levels' impedance gain.
struct FlightPoint {
    double x, y;
    double altitude_m;
    u64 horizons;
    float impedance_gain;
    u32 _pad;
};

// Up to FLIGHT_TILE_POINTS points sharing one box slice (`count` boxes from `first`, heard within
// `within_m` with `weight` at `coarse_m`).
struct FlightBatch {
    double within_m;
    u32 first;
    u32 count;
    u32 weight;
    u32 point_count;
    u32 points[FLIGHT_TILE_POINTS];
    u32 sums[FLIGHT_TILE_POINTS];
    float coarse_m;
    u32 _pad;
};

#define FLIGHT_WEIGHT_ONE 0u
#define FLIGHT_WEIGHT_FAR 1u
#define FLIGHT_WEIGHT_NEAR 2u

// paint/src/flight_boxes.rs FlightWeight::at: the smoothstep from 1.5 to 3 times the hum's
// spacing.
__device__ __forceinline__ float flight_weight(u32 kind, float distance_m, float coarse_m) {
    if (kind == FLIGHT_WEIGHT_ONE) return 1.0f;
    float fraction = clampf((distance_m - 1.5f * coarse_m) / (1.5f * coarse_m), 0.0f, 1.0f);
    float far = fraction * fraction * (3.0f - 2.0f * fraction);
    return kind == FLIGHT_WEIGHT_FAR ? far : 1.0f - far;
}

// physics::doc29::screening::path_difference_loss_db
__device__ __forceinline__ float path_difference_loss_db(float path_difference_m) {
    float raw = 10.0f * log10f(3.0f + PATH_DIFFERENCE_SLOPE_PER_M * fmaxf(path_difference_m, 0.0f));
    return clampf(raw - GRAZING_LOSS_DB, 0.0f, SCREENING_CAP_DB);
}

// physics::doc29::screening::edge_loss_db; the path difference without cancellation
// (common.cuh triangle_excess: the edge lies ahead of the receiver toward the source).
__device__ __forceinline__ float edge_loss_db(float edge_range_m, float edge_height_m, float source_range_m, float source_height_m) {
    bool blocks = edge_range_m < source_range_m && edge_height_m * source_range_m > source_height_m * edge_range_m;
    if (!blocks) return 0.0f;
    PlanePoint receiver{0.0f, 0.0f}, edge{edge_range_m, edge_height_m}, source{source_range_m, source_height_m};
    return path_difference_loss_db(triangle_excess(receiver, edge, source));
}

// popup::aircraft::horizons::SectorEdges::loss_db over `sectors` sectors stored from `at`: the
// steepest tangent of all, then per sector its steepest and six bands' (range, tangent), NaN range
// for an empty band. Uses fast f32 atan2f away from sector edges and falls back to f64 near them
// so sector selection matches the CPU's f64 sector_of.
__device__ float horizon_loss_db(const float* at, int sectors, double x, double y, float z) {
    double range_sq = x * x + y * y;
    if (range_sq <= 1.0) return 0.0f;
    float range_m = sqrtf((float)range_sq);
    if (z >= at[0] * range_m) return 0.0f;
    float af = atan2f((float)y, (float)x);
    if (af < 0.0f) af += QM_TAU;
    float sf = af * ((float)sectors / QM_TAU);
    int sector = min((int)sf, sectors - 1);
    float frac = sf - floorf(sf);
    if (frac < 1e-3f || frac > 1.0f - 1e-3f) {
        double angle = atan2(y, x);
        if (angle < 0.0) angle += QM_TAU_F64;
        sector = min((int)(angle / QM_TAU_F64 * (double)sectors), sectors - 1);
    }
    const float* edges = at + 1 + sector * (1 + 2 * HORIZON_BANDS);
    if (z >= edges[0] * range_m) return 0.0f;
    float loss = 0.0f;
    for (int band = 0; band < HORIZON_BANDS; band++) {
        float edge_range = edges[1 + 2 * band], tangent = edges[2 + 2 * band];
        if (isnan(edge_range)) continue;
        loss = fmaxf(loss, edge_loss_db(edge_range, tangent * edge_range, range_m, z));
    }
    return loss;
}

// physics::doc29::npd::NpdPosition::at and linear
struct NpdPosition {
    int interval;
    float fraction;
    float slant_m;
};

__device__ __forceinline__ NpdPosition npd_position(float slant_m) {
    NpdPosition position;
    position.slant_m = fmaxf(slant_m, NPD_NEAREST_SLANT_M);
    float log_d = log10f(position.slant_m * (1.0f / METRES_PER_FOOT));
    int interval = 0;
#pragma unroll
    for (int k = NPD_DISTANCES - 2; k >= 1; k--) {
        if (log_d > LOG10_NPD_DISTANCES_FT[k]) {
            interval = k;
            break;
        }
    }
    position.interval = interval;
    position.fraction = (log_d - LOG10_NPD_DISTANCES_FT[interval]) * INV_LOG10_NPD_DIFF[interval];
    return position;
}

__device__ __forceinline__ float npd_linear(const NpdPosition& position, const float* curve) {
    float lower = curve[position.interval];
    return lower + position.fraction * (curve[position.interval + 1] - lower);
}

// physics::doc29::boxes::box_level_db
__device__ __forceinline__ float box_level_db(const float* levels, float tail_db, const NpdPosition& position) {
    float last = levels[NPD_DISTANCES - 1], slant_m = position.slant_m;
    if (slant_m < NPD_LAST_DISTANCE_M) return npd_linear(position, levels);
    if (isinf(last) && last < 0.0f) return -QM_INFINITY;
    float absorption_db_per_m = fmaxf((last - TAIL_SPHERICAL_DB - tail_db) * INV_TAIL_SPAN_M, 0.0f);
    return last - 20.0f * log10f(slant_m * (1.0f / NPD_LAST_DISTANCE_M)) - absorption_db_per_m * (slant_m - NPD_LAST_DISTANCE_M);
}

// physics::doc29::corrections::finite_segment_energy_fraction. The arctangents' difference is
// taken as one arctangent while both ends lie on one side: two single-precision values near pi/2
// (a far segment pointing at the receiver) would cancel to nothing.
__device__ __forceinline__ float finite_segment_energy_fraction(float along_m, float length_m, float scaled_distance_m) {
    if (length_m < 1.0f || scaled_distance_m < 1.0f) return 1.0f;
    float inv_s = 1.0f / scaled_distance_m;
    float alpha_start = -along_m * inv_s;
    float alpha_end = -(along_m - length_m) * inv_s;
    float product = alpha_start * alpha_end;
    float angle = product > -1.0f ? atanf((alpha_end - alpha_start) / (1.0f + product)) : atanf(alpha_end) - atanf(alpha_start);
    float rational = alpha_end / (1.0f + alpha_end * alpha_end) - alpha_start / (1.0f + alpha_start * alpha_start);
    return fmaxf((rational + angle) * (1.0f / QM_PI), 1e-15f);
}

// physics::doc29::corrections::lateral_attenuation_db
__device__ __forceinline__ float lateral_attenuation_db(float height_m, float lateral_m) {
    float beta_deg = atanf(height_m / fmaxf(lateral_m, 0.01f)) * (180.0f / QM_PI);
    if (beta_deg > 50.0f) return 0.0f;
    float gamma = lateral_m <= 914.0f ? 1.089f * (1.0f - expf(-0.00274f * lateral_m)) : 1.0f;
    float lambda_beta = beta_deg < 0.0f ? 10.857f : 1.137f - 0.0229f * beta_deg + 9.72f * expf(-0.142f * beta_deg);
    return gamma * lambda_beta;
}

// physics::doc29::corrections::installation_energy_gain, wing (0) and fuselage (1); propellers 1
__device__ __forceinline__ float installation_energy_gain(int installation, float height_m, float slant_m) {
    float a = installation == 0 ? 0.0039f : 0.1225f;
    float b = installation == 0 ? 0.062f : 0.329f;
    float c = installation == 0 ? 0.8786f : 1.0f;
    height_m = fmaxf(height_m, 0.0f);
    float sin_squared = height_m * height_m / fmaxf(slant_m * slant_m, 1e-12f);
    float cos_squared = 1.0f - sin_squared;
    float numerator = a * cos_squared + sin_squared;
    float difference = cos_squared - sin_squared;
    float denominator = c * 4.0f * sin_squared * cos_squared + difference * difference;
    return denominator > 0.0f && numerator > 0.0f ? powf(numerator, b) / denominator : 1.0f;
}

// One average piece's SEL energy per period at the receiver (physics::doc29::boxes::
// average_piece_sel), using box-invariant unit-axis identities to avoid per-point f64 sqrt/div.
__device__ void average_piece_sel(const FlightBox& b, double cx, double cy, double cz, double gradient,
                                  const float* terrain, const float* buildings, float* sel_energy) {
    double L = b.length_m;
    double inv_1pg2 = 1.0 / (1.0 + gradient * gradient);
    double along_d = 0.5 - (cx * b.cos_axis + cy * b.sin_axis + cz * gradient) * inv_1pg2 / L;
    double clamped = fmin(fmax(along_d, 0.0), 1.0);
    double off_line = (along_d - 0.5) * L;
    double off_seg = (clamped - 0.5) * L;
    double on_line_x = cx + off_line * b.cos_axis;
    double on_line_y = cy + off_line * b.sin_axis;
    double on_line_z = cz + off_line * gradient;
    double on_seg_x = cx + off_seg * b.cos_axis;
    double on_seg_y = cy + off_seg * b.sin_axis;
    double on_seg_z = cz + off_seg * gradient;
    double lat_d = fabs(cx * b.sin_axis - cy * b.cos_axis);
    double slant_sq_d = on_line_x * on_line_x + on_line_y * on_line_y + on_line_z * on_line_z;
    float lateral_m = (float)lat_d;
    float slant_m = sqrtf((float)slant_sq_d);
    float height_m = copysignf(sqrtf(fmaxf((float)(slant_sq_d - lat_d * lat_d), 0.0f)), (float)on_line_z);
    float stretch = sqrtf(1.0f + (float)(gradient * gradient));
    float lambda_height_m = (along_d >= 0.0 && along_d <= 1.0) ? height_m : (float)on_seg_z * stretch;
    float segment_length_m = fmaxf((float)L * stretch, 1.0f);
    NpdPosition position = npd_position(slant_m);
    float scaled_distance_m = expf(npd_linear(position, b.lg_scaled_distance) * QM_LN_10);
    float along_m = (float)along_d * segment_length_m;
    float lateral_attenuation = lateral_attenuation_db(lambda_height_m, lateral_m);
    float corrections[3] = {installation_energy_gain(0, height_m, slant_m), installation_energy_gain(1, height_m, slant_m), 1.0f};
    float fraction = clampf(log10f(slant_m * (1.0f / INSTALLATION_SHARE_NEAR_M)) * INV_LOG10_INSTALL_SPAN, 0.0f, 1.0f);
    float terrain_loss = 0.0f, building_loss = 0.0f;
    if (b.flags & BOX_FLAG_SCREENED) {
        terrain_loss = horizon_loss_db(terrain, TERRAIN_SECTORS, on_line_x, on_line_y, (float)on_line_z);
        building_loss = horizon_loss_db(buildings, BUILDING_SECTORS, on_seg_x, on_seg_y, (float)on_seg_z);
    }
    // physics::doc29::screening::screened_sel_db(0, ...) - lateral attenuation
    float attenuation_gain = energy_of_level(-fmaxf(fmaxf(terrain_loss, building_loss) - lateral_attenuation, 0.0f) - lateral_attenuation);
    for (int period = 0; period < PERIODS; period++) {
        if ((b.flags >> (BOX_FLAG_SILENT_SHIFT + period)) & 1u) {
            sel_energy[period] = 0.0f;
            continue;
        }
        float length_m = fmaxf(b.piece_length_m[period] * stretch, 1.0f);
        float finite = finite_segment_energy_fraction(along_m + 0.5f * (length_m - segment_length_m), length_m, scaled_distance_m);
        float installation = 0.0f;
        for (int k = 0; k < 3; k++) {
            float share = b.installation_shares[period][0][k] + fraction * (b.installation_shares[period][1][k] - b.installation_shares[period][0][k]);
            installation += share * corrections[k];
        }
        if (!(installation > 0.0f)) installation = 1.0f;
        sel_energy[period] = energy_of_level(box_level_db(b.levels_db[period], b.tail_levels_db[period], position)) * finite * installation * attenuation_gain;
    }
}

// popup::aircraft::FlightPasses::add_pass: f32 fast path away from 3 dB class edges, exact f64
// fallback near edges so pass-class decisions match the CPU's double-precision boundaries.
__device__ __forceinline__ int pass_class(double energy, double passing) {
    float level_f = 10.0f * log10f((float)(energy / passing));
    float pos_f = (level_f - (float)PASS_LOWEST_DB_F64) * (1.0f / (float)PASS_CLASS_DB_F64);
    if (pos_f < -1e-3f) return 0;
    if (pos_f > (float)(PASS_CLASSES - 1) + 1e-3f) return PASS_CLASSES - 1;
    float dist_edge = fabsf(pos_f - rintf(pos_f));
    if (dist_edge > 1e-3f) return min(max((int)pos_f, 0), PASS_CLASSES - 1);
    double level_db = 10.0 * log10(energy / passing);
    int class_of = (int)fmax((level_db - PASS_LOWEST_DB_F64) / PASS_CLASS_DB_F64, 0.0);
    return min(class_of, PASS_CLASSES - 1);
}

// Per batch of up to FLIGHT_TILE_POINTS points sharing one box slice: filters boxes via coalesced
// `box_pos` reads, loads each reaching `FlightBox` once for all points in the tile, accumulates
// pass classes in shared memory, and flushes once per block to global `sums`.
extern "C" __global__ void flight_sums(const double2* box_pos, const FlightBox* boxes, const FlightPoint* points,
                                       const float* horizons, const FlightBatch* batches, double* sums) {
    const FlightBatch batch = batches[blockIdx.x];
    int pcount = (int)batch.point_count;
    double px[FLIGHT_TILE_POINTS], py[FLIGHT_TILE_POINTS], palt[FLIGHT_TILE_POINTS];
    float pimp[FLIGHT_TILE_POINTS];
    const float* pterr[FLIGHT_TILE_POINTS];
    const float* pbldg[FLIGHT_TILE_POINTS];
    for (int j = 0; j < pcount; j++) {
        const FlightPoint pt = points[batch.points[j]];
        px[j] = pt.x;
        py[j] = pt.y;
        palt[j] = pt.altitude_m;
        pimp[j] = pt.impedance_gain;
        pterr[j] = horizons + pt.horizons;
        pbldg[j] = pterr[j] + TERRAIN_HORIZON_FLOATS;
    }
    double reach_m = fmin(batch.within_m, AIRCRAFT_REACH_M_F64);
    if (batch.weight == FLIGHT_WEIGHT_NEAR) {
        reach_m = fmin(reach_m, 3.0 * (double)batch.coarse_m);
    }
    double reach_sq = reach_m * reach_m;
    __shared__ double sh_total[FLIGHT_TILE_POINTS][PERIODS];
    __shared__ double sh_energy[FLIGHT_TILE_POINTS][PERIODS * PASS_CLASSES];
    __shared__ double sh_passing[FLIGHT_TILE_POINTS][PERIODS * PASS_CLASSES];
    int total_classes = pcount * PERIODS * PASS_CLASSES;
    for (int i = threadIdx.x; i < total_classes; i += blockDim.x) {
        int j = i / (PERIODS * PASS_CLASSES), c = i % (PERIODS * PASS_CLASSES);
        sh_energy[j][c] = 0.0;
        sh_passing[j][c] = 0.0;
    }
    if (threadIdx.x < pcount * PERIODS) {
        sh_total[threadIdx.x / PERIODS][threadIdx.x % PERIODS] = 0.0;
    }
    __syncthreads();
    double energy[FLIGHT_TILE_POINTS][PERIODS];
    for (int j = 0; j < pcount; j++) {
        for (int period = 0; period < PERIODS; period++) energy[j][period] = 0.0;
    }
    for (u32 k = threadIdx.x; k < batch.count; k += blockDim.x) {
        double2 pos = box_pos[batch.first + k];
        u32 active = 0u;
        float shares[FLIGHT_TILE_POINTS];
        double dx[FLIGHT_TILE_POINTS], dy[FLIGHT_TILE_POINTS];
        for (int j = 0; j < pcount; j++) {
            double ex = pos.x - px[j], ny = pos.y - py[j];
            double dist_sq = ex * ex + ny * ny;
            if (dist_sq > reach_sq) continue;
            float share = batch.weight == FLIGHT_WEIGHT_ONE
                ? 1.0f
                : flight_weight(batch.weight, sqrtf((float)dist_sq), batch.coarse_m);
            if (share <= 0.0f) continue;
            active |= 1u << j;
            shares[j] = share;
            dx[j] = ex;
            dy[j] = ny;
        }
        if (active == 0u) continue;
        const FlightBox b = boxes[batch.first + k];
        bool heli = (b.flags & BOX_FLAG_HELICOPTER) != 0u;
        bool spread = b.gradient_spread > 0.0;
        for (int j = 0; j < pcount; j++) {
            if (!((active >> j) & 1u)) continue;
            double cz = b.centroid_altitude_m - palt[j];
            float sel[PERIODS];
            if (!spread) {
                average_piece_sel(b, dx[j], dy[j], cz, b.gradient, pterr[j], pbldg[j], sel);
            } else {
                float upper[PERIODS];
                average_piece_sel(b, dx[j], dy[j], cz, b.gradient - b.gradient_spread, pterr[j], pbldg[j], sel);
                average_piece_sel(b, dx[j], dy[j], cz, b.gradient + b.gradient_spread, pterr[j], pbldg[j], upper);
                for (int period = 0; period < PERIODS; period++) sel[period] = 0.5f * (sel[period] + upper[period]);
            }
            double share_d = (double)shares[j];
            double impedance = heli ? 1.0 : (double)pimp[j];
            for (int period = 0; period < PERIODS; period++) {
                double e = share_d * (double)sel[period] * impedance / PERIOD_SECONDS_F64[period];
                double passing = share_d * b.passing[period];
                energy[j][period] += e;
                if (e > 0.0 && passing > 0.0) {
                    int class_of = period * PASS_CLASSES + pass_class(e, passing);
                    atomicAdd(&sh_energy[j][class_of], e);
                    atomicAdd(&sh_passing[j][class_of], passing);
                }
            }
        }
    }
    for (int j = 0; j < pcount; j++) {
        for (int period = 0; period < PERIODS; period++) {
            if (energy[j][period] > 0.0) atomicAdd(&sh_total[j][period], energy[j][period]);
        }
    }
    __syncthreads();
    for (int i = threadIdx.x; i < total_classes; i += blockDim.x) {
        int j = i / (PERIODS * PASS_CLASSES), c = i % (PERIODS * PASS_CLASSES);
        double se = sh_energy[j][c], sp = sh_passing[j][c];
        if (se > 0.0 || sp > 0.0) {
            double* at = sums + (u64)batch.sums[j] * FLIGHT_SUMS;
            if (se > 0.0) atomicAdd(&at[PERIODS + c], se);
            if (sp > 0.0) atomicAdd(&at[PERIODS + PERIODS * PASS_CLASSES + c], sp);
        }
    }
    if (threadIdx.x < pcount * PERIODS) {
        int j = threadIdx.x / PERIODS, period = threadIdx.x % PERIODS;
        double tot = sh_total[j][period];
        if (tot > 0.0) atomicAdd(&sums[(u64)batch.sums[j] * FLIGHT_SUMS + period], tot);
    }
}

// The sizes of the records the host writes, in aircraft.rs FLIGHT_STRUCT_SIZES's order.
extern "C" __global__ void flight_struct_sizes(u64* out) {
    out[0] = sizeof(FlightBox);
    out[1] = sizeof(FlightPoint);
    out[2] = sizeof(FlightBatch);
}
