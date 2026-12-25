#include "math.h"
#include <stdlib.h>

int c_runtime_math_smoke(void) {
    if (fabs(-2.5) != 2.5
        || fabs(sin(1.5707963267948966) - 1.0) > 0.00000001
        || fabs(atan(1.0) - 0.7853981633974483) > 0.00000001
        || fabs(tan(0.7853981633974483) - 1.0) > 0.00000001) {
        return 1;
    }
    if (atof(" -12.5tail") != -12.5) {
        return 2;
    }
    if (atof("1.25e2") != 125.0) {
        return 3;
    }
    if (fabs(atof("3e-2") - 0.03) > 0.000000000001) {
        return 4;
    }
    if (atof("no digits") != 0.0) {
        return 5;
    }
    return 0;
}
