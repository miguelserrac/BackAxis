import multiprocessing

if __name__ == "__main__":
    multiprocessing.freeze_support()
    from backaxis.server import main

    main()
