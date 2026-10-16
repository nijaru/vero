# Compile-rejection control: a field capture retains the aggregate origin.
def invoke[F: def(mut List[Int]) -> None](mut values: List[Int], account: F):
    account(values)


struct Processor:
    var values: List[Int]
    var calls: Int

    def __init__(out self):
        self.values = List[Int]()
        self.calls = 0

    def run(mut self):
        ref calls = self.calls

        def account(mut values: List[Int]) {mut calls}:
            calls += 1
            values.append(7)

        invoke(self.values, account)


def main():
    var processor = Processor()
    processor.run()
