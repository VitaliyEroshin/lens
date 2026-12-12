bool check();

bool allowed(int value, bool ready) {
    switch (value) {
        case 1: return ready && check();
        case 2: return true;
        default: return false;
    }
}
