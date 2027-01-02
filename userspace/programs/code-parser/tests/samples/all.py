"""What it does."""
import os
from a.b import c as d

@cached(size=3)
class Table(Base):
    rows: list[int] = []

    def add(self, row, *more, key=None) -> bool:
        if row is None or not more:
            return False
        elif row in self.rows:
            raise ValueError(f"{row!r} is in {len(self.rows):>3}")
        else:
            self.rows.append(row)
        for one in more:
            try:
                await one
            except (OSError, KeyError) as why:
                print('no', why, sep="\t")
        return True

total = sum(x ** 2 for x in range(10) if x % 2 == 0) + 0x1f
text = '''two
lines'''
