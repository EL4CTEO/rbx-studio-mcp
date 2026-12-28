Reads properties, attributes, tags and children of one or more instances. Pass every path in one call.

Detail levels:
  concise  — class and child count
  standard — the properties that characterise the class
  full     — every readable property; expensive, one or two instances at most

Bad paths come back under `failures`; the valid ones still return.
