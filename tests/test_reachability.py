from lens.report import report
from lens.parsers.python import PythonParser


def script(source):
    return PythonParser().parse("solution.py", source.encode())


def test_unreachable_cycle_counts_each_code_line_once():
    file = script('''
def a():
    """Unused."""
    def inner():
        return b()
    # Ignore comments too.
    return inner()

async def b():
    return a()

def main():
    return main

if __name__ == "__main__":
    main()
''')
    metrics = report((file,))
    assert metrics.unreachable_functions == 2
    assert metrics.unreachable_sloc == 6
    assert metrics.unreachable_fraction == 6 / metrics.sloc
    assert report((file, file)).unreachable_fraction is None


def test_rebinding_and_disabled_entry_point():
    file = script('''
def run(): return 1
saved = run
def run(): return 2
if __name__ == "__main__" and False:
    run()
def run(): return 3
if __name__ == "__main__":
    saved()
    run()
''')
    assert file.unreachable_definitions == (range(4, 5),)


def test_callbacks_defaults_and_registration():
    file = script('''
def callback(): pass
def register(f): return f
@register
def handler(fn=callback): fn()
def start(): handler()
if __name__ == "__main__":
    start()
''')
    assert report((file,)).unreachable_fraction == 0


def test_library_is_not_a_script():
    assert report((script("def public(): pass"),)).unreachable_sloc is None
