# 2048 Solver

This project is mostly a personal project to help learn rust multi-threading. I uploaded it here because I find it was an interesting project.
I have not benchmarked it to compare to my previous attempt in Java, which was my final year university project. 


This rewire was largly inspired by coming across the work of [Robert Xiao](https://github.com/nneonneo/2048-ai) towards the end of my project.
The bitwise logic is more or less translated into rust after understanding what it did.

Much of the game logic and heuristic was derived from his work

The algorithm used is a basic expecti-max algorithm, working off of probability rather than a maximum depth. The probability threshold was also inspired
by the same project, but I went with a simple expecti-max algorithm, as I already understood it quite well and this project was more about multi-threading than the algorithm.


# Performance
This project is able to reach 4096 somewhat frequently and sometimes 8192 on the default setup.
I have not fully benchmarked this version, frankly it makes my CPU reach concerning temperatures.

