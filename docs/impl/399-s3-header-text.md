# Header text in S3 signatures

`pkg.s3` lowercased a header name and collapsed the spaces of a value by writing
one byte at a time to a builder, and compared names with its own byte loop. Copy
runs of unchanged bytes, and use the order of `str`, which is bytewise. The
canonical request and its order are unchanged; `pkg_s3` owns both, with the
published signature vectors.

## Decision

Keep. Apple M1, release build, two headers and one query field, median of four
alternating runs: `request` 6380 to 6155 ns, `presign` 5995 to 5770 ns. The five
HMACs of a signature take about 2900 ns of each. Most of the rest is about 60
small strings; one request on the network costs far more than all of them.
