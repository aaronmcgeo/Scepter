/* Benchmark reference for bench/nbody.scep: the same simulation, written by hand in C. */
#include <math.h>
#include <stdio.h>

#define STEPS 1000000
#define DT 0.001
#define N 5

typedef struct { double x, y, z, vx, vy, vz, mass; } Body;

static double energy(const Body *b) {
    double e = 0.0;
    for (int i = 0; i < N; i++) {
        e += 0.5 * b[i].mass * (b[i].vx * b[i].vx + b[i].vy * b[i].vy + b[i].vz * b[i].vz);
        for (int j = i + 1; j < N; j++) {
            double dx = b[i].x - b[j].x, dy = b[i].y - b[j].y, dz = b[i].z - b[j].z;
            e -= b[i].mass * b[j].mass / sqrt(dx * dx + dy * dy + dz * dz);
        }
    }
    return e;
}

static void advance(Body *b) {
    for (int i = 0; i < N; i++) {
        for (int j = i + 1; j < N; j++) {
            double dx = b[i].x - b[j].x, dy = b[i].y - b[j].y, dz = b[i].z - b[j].z;
            double d2 = dx * dx + dy * dy + dz * dz;
            double mag = DT / (d2 * sqrt(d2));
            double bm = b[i].mass * mag, cm = b[j].mass * mag;
            b[i].vx -= dx * cm;
            b[i].vy -= dy * cm;
            b[i].vz -= dz * cm;
            b[j].vx += dx * bm;
            b[j].vy += dy * bm;
            b[j].vz += dz * bm;
        }
    }
    for (int i = 0; i < N; i++) {
        b[i].x += DT * b[i].vx;
        b[i].y += DT * b[i].vy;
        b[i].z += DT * b[i].vz;
    }
}

int main(void) {
    Body b[N] = {{0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 40.0}};
    for (int k = 1; k < N; k++) {
        double r = k * 1.5, v = sqrt(40.0 / r), side = k % 2 == 0 ? 1.0 : -1.0;
        b[k] = (Body){r, 0.1 * k, 0.0, 0.0, side * v, 0.01 * k, 0.001 * k};
    }
    printf("%.17g\n", energy(b));
    for (int s = 0; s < STEPS; s++) advance(b);
    printf("%.17g\n", energy(b));
    return 0;
}
