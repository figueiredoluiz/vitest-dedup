export default {
  test: {
    name: 'legacy-shared-worker',
    isolate: false,
    poolOptions: { forks: { singleFork: true, isolate: false } },
  },
}
