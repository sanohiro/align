// Runs the cases which run.py writes behind this file.
#include <stdio.h>
#include <string.h>
#include <time.h>
#ifdef __APPLE__
#include <libproc.h>
#include <pthread/qos.h>
#include <unistd.h>
#endif

struct test {
  const char *area, *name;
  int64_t n;
  double per; // work of one element
  const char *kinds;
  uint64_t (*call[3])(int64_t);
};

static uint64_t bits_f(double value) {
  uint64_t bits;
  if (value != value) return 1;
  memcpy(&bits, &value, 8);
  return bits;
}

// Cycles of this process where the system counts them: other programs disturb them less than time.
static bool by_time;
static double now(void) {
#ifdef __APPLE__
  struct rusage_info_v4 info;
  if (!by_time && proc_pid_rusage(getpid(), RUSAGE_INFO_V4, (rusage_info_t *)&info) == 0) return (double)info.ri_cycles;
#endif
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return t.tv_sec * 1e9 + t.tv_nsec;
}

static void fill(void);
static _Alignas(64) char out_area_out[8 << 20];

static uint64_t seed = 0x9E3779B97F4A7C15;
static uint32_t next(void) {
  seed = seed * 6364136223846793005u + 1442695040888963407u;
  return seed >> 33;
}

// Another number for each call which is timed: a case with `k=fresh:i64` makes new input of it, which no
// branch predictor has seen.
static int64_t fresh;

// The value of one call, and with it what the call has written.
static uint64_t result(uint64_t (*call)(int64_t), int64_t n) {
  int64_t bytes = (n < 256 ? 256 : n) * 8;
  memset(out_area_out, 0, bytes);
  fresh = 1;
  uint64_t value = call(n);
  for (int64_t i = 0; i < bytes; i += 8) {
    uint64_t word;
    memcpy(&word, out_area_out + i, 8);
    value = (value ^ word) * 0x9E3779B97F4A7C15u;
    value ^= value >> 32;
  }
  return value;
}

static double measure(uint64_t (*call)(int64_t), int64_t n, int64_t rounds) {
  volatile uint64_t sink;
  double begin = now();
  for (int64_t r = 0; r < rounds; r++, fresh++) sink = call(n);
  (void)sink;
  return (now() - begin) / rounds;
}

static int run(const struct test *tests, size_t count, int runs) {
#ifdef __APPLE__
  pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
#endif
  const char *time = getenv("ALIGN_BENCH_TIME");
  by_time = time && *time;
  fill();
  for (size_t t = 0; t < count; t++) {
    const struct test *test = &tests[t];
    int arms = (int)strlen(test->kinds), equal = 1;
    double best[3] = {1e300, 1e300, 1e300};
    int64_t rounds[3];
    uint64_t want = result(test->call[0], test->n);
    for (int a = 0; a < arms; a++) {
      if (result(test->call[a], test->n) != want) equal = 0;
      double once = measure(test->call[a], test->n, 3);
      rounds[a] = once > 3e6 ? 1 : (int64_t)(3e6 / (once + 1)) + 1;
    }
    for (int r = 0; r < runs; r++) {
      for (int i = 0; i < arms; i++) {
        int a = r % 2 ? arms - 1 - i : i;
        double took = measure(test->call[a], test->n, rounds[a]);
        if (took < best[a]) best[a] = took;
      }
    }
    printf("%s\t%s\t%lld\t%d\t%s", test->area, test->name, (long long)test->n, equal, test->kinds);
    for (int a = 0; a < arms; a++) printf("\t%.5f", best[a] / (test->n * test->per));
    printf("\n");
    fflush(stdout);
  }
  return 0;
}
