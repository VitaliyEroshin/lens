def parse_rows(rows: list[str], *, enabled: bool = True):
    values = []
    errors = []
    try:
        for row in rows:
            while enabled and row:
                if row.startswith("#"):
                    break
                head, _, row = row.partition(",")
                values.append(int(head))
    except ValueError as error:
        errors.append(str(error))
    else:
        values.sort()
    finally:
        values.reverse()
    return [(x, y) for x in values for y in values], errors
