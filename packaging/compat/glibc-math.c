/* glibc 2.43 gave some maths functions new versions. A program built there
   would not start on an older distribution, so call the long-standing ones. */
#if defined(__x86_64__)
#define OLD "GLIBC_2.2.5"
#elif defined(__aarch64__)
#define OLD "GLIBC_2.17"
#endif

#define ONE(name)                                          \
    __asm__(".symver old_" #name "," #name "@" OLD);       \
    extern float old_##name(float);                        \
    float __wrap_##name(float x) { return old_##name(x); }

ONE(acosf)
ONE(acoshf)
ONE(asinf)
ONE(coshf)
ONE(sinhf)

__asm__(".symver old_atan2f,atan2f@" OLD);
extern float old_atan2f(float, float);
float __wrap_atan2f(float y, float x) { return old_atan2f(y, x); }
