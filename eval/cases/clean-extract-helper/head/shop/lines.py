def line_total(line):
    return line.cents * line.count


def total(lines):
    return sum(line_total(line) for line in lines)
