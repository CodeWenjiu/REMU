// Independent SDK reference for the tool0 test; not linked into robot_arm.
#include <math.h>
#include <mujoco/mujoco.h>
#include <stdio.h>
#include <stdlib.h>

static void read_values(mjtNum *dst, int count) {
    for (int i = 0; i < count; ++i) {
        float v;
        if (scanf("%f", &v) != 1 || !isfinite(v)) {
            fprintf(stderr, "Invalid Lois FK sample\n");
            exit(1);
        }
        dst[i] = v;
    }
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    char error[1024];
    mjModel *m = mj_loadXML(argv[1], NULL, error, sizeof error);
    if (!m) {
        fprintf(stderr, "%s\n", error);
        return 1;
    }
    int site = mj_name2id(m, mjOBJ_SITE, "tool0");
    if (site < 0 || m->nq != 11 || m->neq != 2) {
        fprintf(stderr, "Expected Lois tool0, 11 positions and 2 connect constraints\n");
        return 1;
    }
    mjData *d = mj_makeData(m);
    if (!d) return 1;
    const char *keys[] = {"cad", "inspect"};
    const int samples = 2 + 7200;
    double sum_p = 0, sum_r = 0, max_p = 0, max_r = 0, loop = 0;
    for (int i = 0; i < samples; ++i) {
        if (i < 2) {
            int key = mj_name2id(m, mjOBJ_KEY, keys[i]);
            if (key < 0) {
                fprintf(stderr, "Missing keyframe: %s\n", keys[i]);
                return 1;
            }
            mj_resetDataKeyframe(m, d, key);
        } else {
            read_values(d->qpos, m->nq);
        }
        mjtNum pos[3], quat[4], ref[4], delta[3];
        read_values(pos, 3);
        read_values(quat, 4);
        mj_forward(m, d);
        const mjtNum *xyz = d->site_xpos + 3 * site;
        mju_mat2Quat(ref, d->site_xmat + 9 * site);
        if (fabs(mju_normalize4(quat) - 1) > 1e-5) {
            fprintf(stderr, "Invalid FK quaternion at sample %d\n", i);
            return 1;
        }
        mju_subQuat(delta, quat, ref);
        double p = mju_dist3(pos, xyz), r = mju_norm3(delta);
        if (!isfinite(p) || !isfinite(r) || d->ne != 6) {
            fprintf(stderr, "Invalid pose or constraint count at sample %d\n", i);
            return 1;
        }
        sum_p += p * p;
        sum_r += r * r;
        max_p = fmax(max_p, p);
        max_r = fmax(max_r, r);
        if (i < 2) {
            printf("%s tool0_mm=[%.5f %.5f %.5f]\n", keys[i],
                   1000 * xyz[0], 1000 * xyz[1], 1000 * xyz[2]);
        } else {
            for (int j = 0; j < d->ne; ++j) {
                if (!isfinite(d->efc_pos[j])) return 1;
                loop = fmax(loop, fabs(d->efc_pos[j]));
            }
        }
    }
    printf("MuJoCo %s tool0 samples=%d position_mm rms=%.9f max=%.9f "
           "rotation_rad rms=%.9g max=%.9g loop_max_mm=%.6f\n",
           mj_versionString(), samples, 1000 * sqrt(sum_p / samples), 1000 * max_p,
           sqrt(sum_r / samples), max_r, 1000 * loop);
    for (int i = 0; i < mjNWARNING; ++i) {
        if (d->warning[i].number) {
            fprintf(stderr, "MuJoCo warning %d during FK check\n", i);
            return 1;
        }
    }
    mj_deleteData(d);
    mj_deleteModel(m);
    if (max_p > 1e-6 || max_r > 1e-5 || loop >= 2e-4) {
        fprintf(stderr, "Expected position <= 1 um, rotation <= 10 urad, loop < 0.2 mm\n");
        return 1;
    }
    return 0;
}
