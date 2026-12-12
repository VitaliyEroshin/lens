namespace project {
struct Record {
    class Nested {
        void work();

        void run() { this->work(); }
    };

    void open();
    void restore();
};

void Record::restore() { open(); }
}
