using Range = int[3];

struct Limits {
    int lower;
    int upper;
};

struct Error {};

Limits limits(const Range& items);
bool valid(int item);
int clean(int item);
void save(int item);
void log(const Error& error);

int process(const Range& items) {
    auto [first, second] = limits(items);
    int count = 0, limit = second - first;
    try {
        for (const auto& item : items) {
            for (;;) {
                if (valid(item)) {
                    save(clean(item));
                    ++count;
                }
                break;
            }
        }
    } catch (const Error& error) {
        log(error);
    }
    return count + limit;
}
