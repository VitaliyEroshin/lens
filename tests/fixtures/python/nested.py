class Registry:
    class Bucket:
        def collect(self, values: list[str]) -> list[str]:
            def append_labels(labels: list[str]) -> None:
                for label in labels:
                    result.append(label.upper())

            result: list[str] = []
            append_labels(list(map(lambda label: label.strip(), values)))
            return result
