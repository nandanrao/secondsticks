// Finds where one recording lies inside another. Used by dev-truth to check hand-made syncs.
//
// usage: sound_match a.f32 b.f32      (8 kHz mono float)
// prints: lag_s  peak/rms  peak/second_peak      where b[n + lag] matches a[n]
//
// Phase correlation over the speech band, so loudness and microphone colour do not matter.
#include <complex.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

#define RATE 8000
#define SIZE (1 << 21)
#define LOW_HZ 150
#define HIGH_HZ 3400
#define SECOND_PEAK_GAP 400

typedef float complex Bin;

static void fft(Bin *x, int n, int sign) {
    for (int i = 1, j = 0; i < n; i++) {
        int bit = n >> 1;
        for (; j & bit; bit >>= 1) j ^= bit;
        j ^= bit;
        if (i < j) { Bin t = x[i]; x[i] = x[j]; x[j] = t; }
    }
    for (int len = 2; len <= n; len <<= 1) {
        Bin *w = malloc(sizeof(Bin) * len / 2);
        for (int k = 0; k < len / 2; k++) w[k] = cexp(sign * 2 * M_PI * I * k / len);
        for (int i = 0; i < n; i += len)
            for (int k = 0; k < len / 2; k++) {
                Bin u = x[i + k], v = x[i + k + len / 2] * w[k];
                x[i + k] = u + v;
                x[i + k + len / 2] = u - v;
            }
        free(w);
    }
}

static int read_samples(const char *path, Bin *x, int limit) {
    FILE *f = fopen(path, "rb");
    if (!f) { perror(path); exit(1); }
    float v;
    int count = 0;
    while (count < limit && fread(&v, sizeof v, 1, f) == 1) x[count++] = v;
    fclose(f);
    return count;
}

int main(int argc, char **argv) {
    if (argc != 3) { fprintf(stderr, "usage: sound_match a.f32 b.f32\n"); return 2; }
    Bin *a = calloc(SIZE, sizeof(Bin)), *b = calloc(SIZE, sizeof(Bin));
    int na = read_samples(argv[1], a, SIZE / 2), nb = read_samples(argv[2], b, SIZE / 2);
    if (na < RATE || nb < RATE) { fprintf(stderr, "under a second of sound\n"); return 3; }

    fft(a, SIZE, -1);
    fft(b, SIZE, -1);
    for (int i = 0; i < SIZE; i++) {
        double hz = (double)(i < SIZE / 2 ? i : SIZE - i) * RATE / SIZE;
        Bin cross = b[i] * conjf(a[i]);
        float size = cabsf(cross);
        a[i] = (hz < LOW_HZ || hz > HIGH_HZ || size < 1e-12) ? 0 : cross / size;
    }
    fft(a, SIZE, 1);

    int at = 0;
    float peak = 0, second = 0;
    double power = 0;
    for (int i = 0; i < nb; i++) {
        float v = fabsf(crealf(a[i]));
        power += v * v;
        if (v > peak) { peak = v; at = i; }
    }
    for (int i = 0; i < nb; i++)
        if (abs(i - at) > SECOND_PEAK_GAP) second = fmaxf(second, fabsf(crealf(a[i])));
    if (power == 0 || second == 0) { fprintf(stderr, "silence\n"); return 3; }
    printf("%.6f %.2f %.3f\n", at / (double)RATE, peak / sqrt(power / nb), peak / second);
    return 0;
}
